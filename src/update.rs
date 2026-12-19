#[cfg(not(feature = "isolated"))]
use super::CLIENT;
use super::VERSION;
use anyhow::{Context, Result, bail, ensure};
use ed25519_dalek::{Signature, VerifyingKey, pkcs8::DecodePublicKey};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::Threading::{
            CreateEventW, EVENT_MODIFY_STATE, GetExitCodeProcess, INFINITE, OpenEventW,
            SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
        },
        UI::Shell::*,
    },
    core::w,
};

pub struct SignedRelease(pub Vec<u8>);

impl SignedRelease {
    pub fn new(
        version: &Version,
        archive: Vec<u8>,
        signature: &[u8],
        key: &VerifyingKey,
    ) -> Result<Self> {
        ensure!(
            version.pre.is_empty() && version.cmp_precedence(&Version::parse(VERSION)?).is_gt(),
            "Expected a newer stable release."
        );
        let message = format!(
            "HoverLibrary-Portable.zip\nv{version}\n{:x}\n",
            Sha256::digest(&archive)
        );
        let signature = Signature::from_slice(signature)
            .map_err(|_| anyhow::anyhow!("Invalid update signature."))?;
        key.verify_strict(message.as_bytes(), &signature)
            .map_err(|_| anyhow::anyhow!("Couldn’t verify the update signature."))?;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
        let entry = zip.by_name("HoverLibrary/HoverLibrary.exe")?;
        let mut bytes = Vec::new();
        entry.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.starts_with(b"MZ") && bytes.len() <= 64 * 1024 * 1024,
            "Invalid update package."
        );
        Ok(Self(bytes))
    }
}

pub struct UpdateCheck {
    pub available: Option<Version>,
    pub failed: bool,
}

impl UpdateCheck {
    pub fn check(home: &std::path::Path, fetch: impl FnOnce() -> Option<String>) -> Self {
        let path = home.join("updates.txt");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let release = fetch().and_then(|body| {
            let data: serde_json::Value = serde_json::from_str(&body).ok()?;
            if data["draft"] != false || data["prerelease"] != false {
                return None;
            }
            let tag = data["tag_name"].as_str()?.strip_prefix('v')?;
            Version::parse(tag)
                .ok()
                .filter(|v| v.pre.is_empty() && v.build.is_empty())
        });
        let failed = release.is_none();
        let latest = if let Some(version) = release {
            if fs::create_dir_all(home).is_ok()
                && let Ok(mut file) = tempfile::NamedTempFile::new_in(home)
                && write!(file, "{now} {version}").is_ok()
            {
                let _ = file.persist(path);
            }
            Some(version)
        } else {
            fs::read_to_string(path).ok().and_then(|saved| {
                let (time, tag) = saved.split_once(' ')?;
                let version = Version::parse(tag).ok()?;
                (time.parse::<u64>().ok()? <= now
                    && version.pre.is_empty()
                    && version.build.is_empty())
                .then_some(version)
            })
        };
        let current = Version::parse(VERSION).expect("Cargo package version");
        Self {
            available: latest.filter(|v| v.cmp_precedence(&current).is_gt()),
            failed,
        }
    }

    pub fn install(version: &Version, handoff: Option<u64>) -> Result<()> {
        ensure!(
            version.pre.is_empty()
                && version.build.is_empty()
                && version.cmp_precedence(&Version::parse(VERSION)?).is_gt(),
            "Expected a newer stable release."
        );
        let exe = env::current_exe()?;
        let folder = exe.parent().context("Missing application folder.")?;
        let hash = format!("{:x}", Sha256::digest(fs::read(&exe)?));
        let backup = folder.join(format!(".hoverlibrary-{hash}.old"));
        let target: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
        let old: Vec<_> = backup.as_os_str().encode_wide().chain([0]).collect();
        let stage = match tempfile::NamedTempFile::new_in(folder) {
            Ok(file) => Some(file),
            Err(e) if handoff.is_none() && e.kind() == std::io::ErrorKind::PermissionDenied => None,
            Err(e) => return Err(e.into()),
        };
        let mut helper = None;
        let mut events = Vec::new();
        if stage.is_none() || handoff.is_some() {
            let token = match handoff {
                Some(token) => token,
                None => {
                    getrandom::u64().map_err(|_| anyhow::anyhow!("Couldn’t start the update."))?
                }
            };
            for step in ["ready", "started", "failed"] {
                let name: Vec<_> = format!("Local\\HoverLibrary-{token}-{step}")
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let event = unsafe {
                    if handoff.is_some() {
                        OpenEventW(
                            EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
                            0,
                            name.as_ptr(),
                        )
                    } else {
                        CreateEventW(ptr::null(), 1, 0, name.as_ptr())
                    }
                };
                if event.is_null() {
                    return Err(std::io::Error::last_os_error().into());
                }
                events.push(unsafe { OwnedHandle::from_raw_handle(event) });
            }
            if stage.is_none() {
                let args: Vec<_> = format!("--apply-release {version} {token}")
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let mut info = SHELLEXECUTEINFOW {
                    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                    fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                    lpVerb: w!("runas"),
                    lpFile: target.as_ptr(),
                    lpParameters: args.as_ptr(),
                    ..Default::default()
                };
                unsafe {
                    if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
                        return Err(std::io::Error::last_os_error().into());
                    }
                    let process = OwnedHandle::from_raw_handle(info.hProcess);
                    let wait = [events[0].as_raw_handle(), process.as_raw_handle()];
                    ensure!(
                        WaitForMultipleObjects(2, wait.as_ptr(), 0, INFINITE) == WAIT_OBJECT_0,
                        "Windows couldn’t apply the signed update. Check your connection and folder permissions."
                    );
                    helper = Some(process);
                }
            }
        }
        if let Some(mut file) = stage {
            #[cfg(feature = "isolated")]
            let (signature, archive) = {
                let dir = std::path::PathBuf::from(
                    env::var_os("HOVERLIBRARY_TRIAL_RELEASE")
                        .context("No isolated release fixture.")?,
                );
                (
                    fs::read(dir.join("HoverLibrary-Portable.zip.sig"))?,
                    fs::read(dir.join("HoverLibrary-Portable.zip"))?,
                )
            };
            #[cfg(not(feature = "isolated"))]
            let (signature, archive) = {
                let url = format!(
                    "https://github.com/AidarSource/hoverlibrary-ebook-reader/releases/download/v{version}/HoverLibrary-Portable.zip"
                );
                let signature = CLIENT
                    .get(format!("{url}.sig"))
                    .header("User-Agent", "HoverLibrary")
                    .call()
                    .context("Couldn’t download the release signature.")?
                    .body_mut()
                    .with_config()
                    .limit(64)
                    .read_to_vec()?;
                let archive = CLIENT
                    .get(url)
                    .header("User-Agent", "HoverLibrary")
                    .config()
                    .timeout_global(Some(std::time::Duration::from_secs(120)))
                    .build()
                    .call()
                    .context("Couldn’t download the update.")?
                    .body_mut()
                    .with_config()
                    .limit(64 * 1024 * 1024)
                    .read_to_vec()?;
                (signature, archive)
            };
            let key = VerifyingKey::from_public_key_pem(include_str!("release-public.pem"))
                .map_err(|_| anyhow::anyhow!("Invalid release verification key."))?;
            let release = SignedRelease::new(version, archive, &signature, &key)?;
            file.write_all(&release.0)?;
            file.as_file().sync_all()?;
            let staged = file.into_temp_path();
            let replacement: Vec<_> = staged.as_os_str().encode_wide().chain([0]).collect();
            ensure!(
                !backup.try_exists()?,
                "The previous update backup still exists. Restart Windows and try again."
            );
            unsafe {
                if ReplaceFileW(
                    target.as_ptr(),
                    replacement.as_ptr(),
                    old.as_ptr(),
                    0,
                    ptr::null(),
                    ptr::null(),
                ) == 0
                {
                    let error = std::io::Error::last_os_error();
                    if !exe.exists() && backup.exists() {
                        fs::rename(&backup, &exe)?;
                    }
                    return Err(error.into());
                }
                if handoff.is_some() {
                    let wait = [events[1].as_raw_handle(), events[2].as_raw_handle()];
                    if SetEvent(events[0].as_raw_handle()) == 0
                        || WaitForMultipleObjects(2, wait.as_ptr(), 0, 60000) != WAIT_OBJECT_0
                    {
                        fs::rename(&backup, &exe)?;
                        return Ok(());
                    }
                    #[cfg(not(feature = "isolated"))]
                    MoveFileExW(old.as_ptr(), ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
                    return Ok(());
                }
            }
        }
        let mut command = std::process::Command::new(&exe);
        command
            .arg("--after-update")
            .arg(std::process::id().to_string())
            .arg(hash);
        #[cfg(feature = "isolated")]
        if let Some(home) = env::args_os().last() {
            command.arg(home);
        }
        let restart = command.spawn();
        if let Some(process) = helper {
            unsafe {
                let mut code = 1;
                let signal = if restart.is_ok() { 1 } else { 2 };
                ensure!(
                    SetEvent(events[signal].as_raw_handle()) != 0
                        && WaitForSingleObject(process.as_raw_handle(), INFINITE) == WAIT_OBJECT_0
                        && GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0
                        && code == 0,
                    "Windows couldn’t finish the update. Check the application folder."
                );
            }
        } else if restart.is_err() && fs::rename(&backup, &exe).is_err() {
            bail!(
                "Restart failed. The previous executable is at {}.",
                backup.display()
            );
        }
        ensure!(
            restart.is_ok(),
            "Couldn’t launch the update. The previous version was restored."
        );
        Ok(())
    }
}
