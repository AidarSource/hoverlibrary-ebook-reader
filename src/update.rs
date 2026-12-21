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
};
#[cfg(windows)]
use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr,
};
#[cfg(windows)]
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

#[cfg(windows)]
const PACKAGE: &str = "HoverLibrary-Portable.zip";
#[cfg(target_os = "macos")]
const PACKAGE: &str = "HoverLibrary-macOS.zip";
#[cfg(target_os = "linux")]
const PACKAGE: &str = "HoverLibrary-Linux-x86_64.zip";

pub struct SignedRelease(pub Vec<u8>);

impl SignedRelease {
    pub fn new(
        version: &Version,
        archive: Vec<u8>,
        signature: &[u8],
        key: &VerifyingKey,
    ) -> Result<Self> {
        ensure!(
            version.pre.is_empty()
                && version.build.is_empty()
                && version.cmp_precedence(&Version::parse(VERSION)?).is_gt(),
            "Expected a newer stable release."
        );
        let message = format!("{PACKAGE}\nv{version}\n{:x}\n", Sha256::digest(&archive));
        let signature = Signature::from_slice(signature)
            .map_err(|_| anyhow::anyhow!("Invalid update signature."))?;
        key.verify_strict(message.as_bytes(), &signature)
            .map_err(|_| anyhow::anyhow!("Couldn’t verify the update signature."))?;
        #[cfg(target_os = "macos")]
        {
            Ok(Self(archive))
        }
        #[cfg(any(windows, target_os = "linux"))]
        {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))?;
            #[cfg(windows)]
            let (path, magic) = ("HoverLibrary/HoverLibrary.exe", b"MZ".as_slice());
            #[cfg(target_os = "linux")]
            let (path, magic) = ("HoverLibrary/HoverLibrary", b"\x7fELF\x02\x01".as_slice());
            let entry = zip.by_name(path)?;
            let mut bytes = Vec::new();
            entry.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
            ensure!(
                bytes.starts_with(magic) && bytes.len() <= 64 * 1024 * 1024,
                "Invalid update package."
            );
            Ok(Self(bytes))
        }
    }

    fn download(version: &Version) -> Result<Self> {
        #[cfg(feature = "isolated")]
        let (signature, archive) = {
            let dir = std::path::PathBuf::from(
                env::var_os("HOVERLIBRARY_TRIAL_RELEASE")
                    .context("No isolated release fixture.")?,
            );
            (
                fs::read(dir.join(format!("{PACKAGE}.sig")))?,
                fs::read(dir.join(PACKAGE))?,
            )
        };
        #[cfg(not(feature = "isolated"))]
        let (signature, archive) = {
            let url = format!(
                "https://github.com/AidarSource/hoverlibrary-ebook-reader/releases/download/v{version}/{PACKAGE}"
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
        Self::new(version, archive, &signature, &key)
    }
}

#[cfg(any(target_os = "macos", test))]
pub struct MacUpdate {
    pub stage: tempfile::TempDir,
    pub bundle: std::path::PathBuf,
}

#[cfg(any(target_os = "macos", test))]
impl MacUpdate {
    pub fn new(parent: &std::path::Path, release: SignedRelease) -> Result<Self> {
        let stage = tempfile::tempdir_in(parent)
            .context("Move HoverLibrary to a writable folder and try again.")?;
        let bundle = stage.path().join("HoverLibrary.app");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(release.0))?;
        let mut remaining = 96 * 1024 * 1024u64;
        for name in [
            "Info.plist",
            "MacOS/HoverLibrary",
            "Resources/HoverLibrary.icns",
            "Resources/Inter-OFL.txt",
            "Resources/OpenSans-OFL.txt",
            "_CodeSignature/CodeResources",
            "CodeResources",
        ] {
            let entry = match zip.by_name(&format!("HoverLibrary.app/Contents/{name}")) {
                Err(zip::result::ZipError::FileNotFound) if name == "CodeResources" => continue,
                result => result?,
            };
            ensure!(
                entry.is_file()
                    && !entry.is_symlink()
                    && entry.size() > 0
                    && entry.size() <= remaining,
                "Invalid macOS update."
            );
            let target = bundle.join("Contents").join(name);
            fs::create_dir_all(target.parent().context("Missing bundle folder")?)?;
            let mut file = fs::File::create_new(target)?;
            let size = entry.size();
            ensure!(
                std::io::copy(&mut entry.take(size + 1), &mut file)? == size,
                "Invalid macOS file size."
            );
            remaining -= size;
            #[cfg(target_os = "macos")]
            if name == "MacOS/HoverLibrary" {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
            file.sync_all()?;
        }
        Ok(Self { stage, bundle })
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
            #[cfg(unix)]
            if let Some(assets) = data["assets"].as_array()
                && ![PACKAGE, &format!("{PACKAGE}.sig")].iter().all(|name| {
                    assets
                        .iter()
                        .any(|asset| asset["name"].as_str() == Some(*name))
                })
            {
                return None;
            }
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

    #[cfg(target_os = "macos")]
    pub fn install(version: &Version, _: Option<u64>) -> Result<()> {
        use std::{ffi::CString, os::unix::ffi::OsStrExt, process::Command};
        let exe = env::current_exe()?.canonicalize()?;
        let app = exe.ancestors().nth(3).context("Missing app bundle.")?;
        ensure!(
            app.extension().is_some_and(|s| s == "app")
                && exe == app.join("Contents/MacOS/HoverLibrary")
                && app.join("Contents/Info.plist").is_file(),
            "Run the packaged HoverLibrary.app to install updates."
        );
        let parent = app.parent().context("Missing application folder.")?;
        let update = MacUpdate::new(parent, SignedRelease::download(version)?)?;
        let contents = update.bundle.join("Contents");
        ensure!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "--all-architectures"])
                .arg(&update.bundle)
                .status()?
                .success(),
            "macOS couldn’t verify the application."
        );
        for (field, value) in [
            (
                "CFBundleIdentifier",
                "com.aidarsource.HoverLibrary".to_owned(),
            ),
            ("CFBundleShortVersionString", version.to_string()),
        ] {
            let output = Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", &format!("Print :{field}")])
                .arg(contents.join("Info.plist"))
                .output()?;
            ensure!(
                output.status.success() && std::str::from_utf8(&output.stdout)?.trim() == value,
                "Unexpected application or version."
            );
        }
        let old = CString::new(app.as_os_str().as_bytes())?;
        let new = CString::new(update.bundle.as_os_str().as_bytes())?;
        if unsafe { libc::renamex_np(old.as_ptr(), new.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(std::io::Error::last_os_error())
                .context("Couldn’t replace HoverLibrary in this folder.");
        }
        let mut command = Command::new(exe);
        command.arg("--after-update");
        #[cfg(feature = "isolated")]
        if let Some(home) = env::args_os().last() {
            command.arg(home);
        }
        if command.spawn().is_err() {
            if unsafe { libc::renamex_np(old.as_ptr(), new.as_ptr(), libc::RENAME_SWAP) } != 0 {
                bail!(
                    "Restart failed. The previous app is in {}.",
                    update.stage.keep().display()
                );
            }
            bail!("Couldn’t launch the update. The previous version was restored.");
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub fn install(version: &Version, _: Option<u64>) -> Result<()> {
        use std::{os::unix::fs::PermissionsExt, process::Command};
        ensure!(
            cfg!(target_arch = "x86_64"),
            "Updates require x86-64 Linux."
        );
        let exe = env::current_exe()?.canonicalize()?;
        let folder = exe.parent().context("Missing application folder.")?;
        let stage = tempfile::tempdir_in(folder)
            .context("Move HoverLibrary to a writable folder and try again.")?;
        let new = stage.path().join("HoverLibrary");
        let old = stage.path().join("previous");
        let release = SignedRelease::download(version)?;
        {
            let mut file = fs::File::create_new(&new)?;
            file.write_all(&release.0)?;
            file.set_permissions(fs::Permissions::from_mode(
                fs::metadata(&exe)?.permissions().mode() & 0o777,
            ))?;
            file.sync_all()?;
        }
        fs::hard_link(&exe, &old)?;
        fs::rename(&new, &exe)?;
        let mut command = Command::new(&exe);
        command.arg("--after-update");
        #[cfg(feature = "isolated")]
        if let Some(home) = env::args_os().last() {
            command.arg(home);
        }
        if command.spawn().is_err() {
            if fs::rename(&old, &exe).is_err() {
                bail!(
                    "Restart failed. The previous app is in {}.",
                    stage.keep().display()
                );
            }
            bail!("Couldn’t launch the update. The previous version was restored.");
        }
        Ok(())
    }

    #[cfg(windows)]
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
            let release = SignedRelease::download(version)?;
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
