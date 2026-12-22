#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod dictionary;
mod import;
mod library;
mod reader;
#[cfg(test)]
mod tests;
mod update;
use eframe::egui::{text::LayoutJob, *};
use library::{Change, Library};
#[cfg(any(windows, target_os = "macos"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use reader::{Appearance, Reader, THEMES};
#[cfg(any(windows, test))]
use semver::Version;
use std::{
    collections::HashMap,
    env, fs,
    path::PathBuf,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, Instant},
};
#[cfg(windows)]
use std::{
    ptr,
    sync::{OnceLock, atomic::AtomicI32},
};
use update::UpdateCheck;
#[cfg(windows)]
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ScreenToClient,
        System::Threading::CreateMutexW,
        UI::{
            Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
            Shell::{DefSubclassProc, SetCurrentProcessExplicitAppUserModelID, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const APP_NAME: &str = "HoverLibrary";
const VERSION: &str = env!("CARGO_PKG_VERSION");
static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into()
});
const BROWN: Color32 = Color32::from_rgb(62, 47, 36);
const WARM: Color32 = Color32::from_rgb(227, 215, 193);
const CREAM: Color32 = Color32::from_rgb(248, 238, 219);
#[cfg(windows)]
const MUTEX: *const u16 = if cfg!(feature = "isolated") {
    w!("HoverLibraryRustTrial21")
} else {
    w!("HoverLibraryInstance")
};
#[cfg(windows)]
unsafe extern "system" fn activate(hwnd: HWND, found: LPARAM) -> i32 {
    unsafe {
        if !GetPropW(hwnd, MUTEX).is_null() && IsWindowVisible(hwnd) != 0 {
            if IsIconic(hwnd) != 0 {
                ShowWindowAsync(hwnd, SW_RESTORE);
            }
            let popup = GetLastActivePopup(hwnd);
            if SetForegroundWindow(popup) == 0 {
                FlashWindow(hwnd, 1);
            }
            *(found as *mut bool) = true;
            return 0;
        }
    }
    1
}

#[cfg(windows)]
static SNAP: [AtomicI32; 9] = [const { AtomicI32::new(-1) }; 9];
#[cfg(windows)]
static WAKE: OnceLock<Context> = OnceLock::new();

#[cfg(windows)]
unsafe extern "system" fn caption(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if message == WM_NCHITTEST && SNAP[3].load(Relaxed) == 1 {
            let mut point = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: (lparam >> 16 & 0xFFFF) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut point);
            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetClientRect(hwnd, &mut client);
            let cell = SNAP[4].load(Relaxed).max(1);
            let border = cell * 5 / 46;
            let framed = IsZoomed(hwnd) == 0 && SNAP[6].load(Relaxed) != 1;
            let left = SNAP[0].load(Relaxed);
            if point.y >= SNAP[1].load(Relaxed)
                && point.y < SNAP[2].load(Relaxed)
                && point.x >= left
                && point.x < left + 2 * cell
                && !(framed && (point.y < border || point.x >= client.right - border))
            {
                return if point.x < left + cell {
                    HTMINBUTTON
                } else {
                    HTMAXBUTTON
                } as LRESULT;
            }
        }
        if (WM_NCMOUSEMOVE..=WM_NCLBUTTONDBLCLK).contains(&message) || message == WM_NCMOUSELEAVE {
            let button = match (message, wparam as u32) {
                (WM_NCMOUSELEAVE, _) => -1,
                (_, HTMINBUTTON) => 0,
                (_, HTMAXBUTTON) => 1,
                _ => -1,
            };
            let held = SNAP[5].load(Relaxed);
            let clicked = message == WM_NCLBUTTONUP && button >= 0 && button == held;
            let pressed = message == WM_NCLBUTTONDOWN
                || message == WM_NCLBUTTONDBLCLK
                || message == WM_NCMOUSEMOVE && button >= 0 && button == held;
            if message == WM_NCMOUSEMOVE && button >= 0 && SNAP[7].load(Relaxed) < 0 {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
            }
            SNAP[7].store(if clicked { -1 } else { button }, Relaxed);
            SNAP[5].store(if pressed { button } else { -1 }, Relaxed);
            if clicked {
                SNAP[8].store(button, Relaxed);
            }
            if let Some(ctx) = WAKE.get() {
                ctx.request_repaint();
            }
            if button >= 0 {
                return 0;
            }
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

#[derive(Default)]
enum Dialog {
    #[default]
    None,
    Folder,
    Delete(i64, String),
    Leave(bool),
}
struct Garden {
    days: u32,
    growing: bool,
    elapsed: f32,
}

impl Garden {
    fn new(home: &std::path::Path, today: u32) -> Self {
        use std::io::Write;
        let path = home.join("garden.txt");
        let (last, days) = fs::read_to_string(&path)
            .ok()
            .and_then(|s| {
                let (date, count) = s.split_once(' ')?;
                Some((date.parse::<u32>().ok()?, count.parse::<u32>().ok()?))
            })
            .unwrap_or_default();
        let growing = today > last;
        let days = days.saturating_add(u32::from(growing));
        if growing
            && let Ok(mut file) = tempfile::NamedTempFile::new_in(home)
            && write!(file, "{today} {days}").is_ok()
        {
            let _ = file.persist(path);
        }
        Self {
            days,
            growing,
            elapsed: 0.,
        }
    }
}

struct Entrance {
    offset: f32,
    cover: f32,
    label: f32,
}

impl Entrance {
    const DURATION: f32 = 1.;

    fn new(seconds: f32, index: usize) -> Self {
        let order = index.min(12) as f32;
        let t = (seconds / Self::DURATION - order * 0.025).max(0.);
        let cover = (t / 0.423).min(1.);
        let label = ((t - 0.123) / 0.481).clamp(0., 1.);
        Self {
            offset: (54. + order * 14.) * (1. - (t / 0.7).min(1.)).powi(4),
            cover: cover * cover * (3. - 2. * cover),
            label: label * label * (3. - 2. * label),
        }
    }
}

struct App {
    launch: f32,
    garden: Option<Garden>,
    updates: Option<UpdateCheck>,
    checking: Option<(mpsc::Receiver<UpdateCheck>, bool)>,
    update_notice: Option<(&'static str, Instant)>,
    installing: Option<(mpsc::Receiver<anyhow::Result<()>>, Arc<AtomicU32>)>,
    home: PathBuf,
    lib: Option<Library>,
    reader: Option<Reader>,
    look: Appearance,
    dialog: Dialog,
    error: String,
    selected: Option<i64>,
    covers: HashMap<i64, Option<(TextureHandle, bool)>>,
    shelf: (f32, f32, f32, f32, bool),
    shelf_pull: f32,
    shelf_at: Instant,
    shelf_grip: Option<f32>,
    lifts: HashMap<i64, f32>,
    lift_at: Option<Instant>,
    fade: Vec<epaint::ClippedShape>,
    shown: HashMap<LayerId, (Vec<epaint::ClippedShape>, Instant)>,
    dismissal: Option<(Vec<epaint::ClippedShape>, Instant)>,
    slide: Option<(Vec<epaint::ClippedShape>, Instant, f32, Rect)>,
    page_seen: u8,
    textures: Vec<TextureHandle>,
    start: Instant,
    scroll: bool,
    lettered: bool,
    levels: [f32; 3],
    origin: Option<Pos2>,
    earlier: Option<Pos2>,
    atlas: usize,
    system_icons: bool,
    naming: Option<(i64, String, Instant, bool)>,
    fade_area: Option<Rect>,
    revealed: bool,
    tick: Instant,
    fade_time: f32,
    opening: bool,
    epoch: u64,
    #[cfg(feature = "isolated")]
    trial: usize,
    #[cfg(feature = "isolated")]
    ticks: Vec<f64>,
}
impl App {
    fn new(
        home: PathBuf,
        lib: Option<Library>,
        look: Appearance,
        dialog: Dialog,
        error: String,
    ) -> Self {
        Self {
            launch: 0.,
            garden: None,
            updates: None,
            checking: None,
            update_notice: None,
            installing: None,
            home,
            lib,
            reader: None,
            look,
            dialog,
            error,
            selected: None,
            covers: HashMap::new(),
            shelf: (0., 0., 0., 0., false),
            shelf_pull: 14.,
            shelf_at: Instant::now(),
            shelf_grip: None,
            lifts: HashMap::new(),
            lift_at: None,
            fade: vec![],
            textures: vec![],
            start: Instant::now(),
            scroll: false,
            lettered: false,
            levels: [0.; 3],
            origin: None,
            earlier: None,
            atlas: 0,
            system_icons: false,
            naming: None,
            fade_area: None,
            shown: HashMap::new(),
            dismissal: None,
            slide: None,
            page_seen: 0,
            revealed: false,
            tick: Instant::now(),
            fade_time: 0.24,
            opening: true,
            epoch: 0,
            #[cfg(feature = "isolated")]
            trial: 0,
            #[cfg(feature = "isolated")]
            ticks: vec![],
        }
    }
}
fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    let mut args = env::args_os().skip(1);
    #[cfg(windows)]
    let action = args.next();
    #[cfg(windows)]
    if action.as_deref() == Some("--apply-release".as_ref()) {
        let version = args.next().and_then(|s| Version::parse(s.to_str()?).ok());
        let token = args.next().and_then(|s| s.to_str()?.parse::<u64>().ok());
        let result = version
            .zip(token)
            .is_some_and(|(v, token)| UpdateCheck::install(&v, Some(token), &|_| {}).is_ok());
        std::process::exit(i32::from(!result));
    }
    #[cfg(windows)]
    if action.as_deref() == Some("--after-update".as_ref()) {
        use sha2::{Digest, Sha256};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        let Some(pid) = args.next().and_then(|s| s.to_str()?.parse::<u32>().ok()) else {
            return Ok(());
        };
        unsafe {
            let parent = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !parent.is_null() {
                let status = WaitForSingleObject(parent, 30000);
                CloseHandle(parent);
                if status != WAIT_OBJECT_0 {
                    return Ok(());
                }
            }
        }
        if let Some(hash) = args.next().and_then(|s| s.into_string().ok())
            && hash.len() == 64
            && hash.bytes().all(|c| c.is_ascii_hexdigit())
            && let Ok(exe) = env::current_exe()
        {
            let old = exe.with_file_name(format!(".hoverlibrary-{hash}.old"));
            if fs::symlink_metadata(&old).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024 * 1024)
                && let Ok(bytes) = fs::read(&old)
                && format!("{:x}", Sha256::digest(bytes)) == hash
            {
                let _ = fs::remove_file(old);
            }
        }
    }
    #[cfg(windows)]
    let lock = unsafe {
        let mut lock = ptr::null_mut();
        for _ in 0..40 {
            lock = CreateMutexW(ptr::null(), 0, MUTEX);
            if lock.is_null() {
                return Ok(());
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                break;
            }
            CloseHandle(lock);
            lock = ptr::null_mut();
            let mut found = false;
            EnumWindows(Some(activate), ptr::addr_of_mut!(found) as isize);
            if found {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if lock.is_null() {
            return Ok(());
        }
        let _ = SetCurrentProcessExplicitAppUserModelID(if cfg!(feature = "isolated") {
            w!("HoverLibraryRustTrial21")
        } else {
            w!("HoverLibrary")
        });
        lock
    };
    #[cfg(feature = "isolated")]
    let home = PathBuf::from(
        env::args_os()
            .skip(1)
            .last()
            .ok_or_else(|| anyhow::anyhow!("Temporary home required"))?,
    );
    #[cfg(all(windows, not(feature = "isolated")))]
    let home = PathBuf::from(env::var_os("APPDATA").expect("APPDATA unavailable")).join(APP_NAME);
    #[cfg(all(target_os = "macos", not(feature = "isolated")))]
    let home = env::home_dir()
        .ok_or_else(|| anyhow::anyhow!("Home folder unavailable"))?
        .join("Library/Application Support")
        .join(APP_NAME);
    #[cfg(all(target_os = "linux", not(feature = "isolated")))]
    let home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| env::home_dir().map(|dir| dir.join(".local/share")))
        .ok_or_else(|| anyhow::anyhow!("Home folder unavailable"))?
        .join(APP_NAME);
    #[cfg(unix)]
    let _instance = {
        #[cfg(target_os = "macos")]
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
        use std::{fs::TryLockError, io::Write, os::unix::fs::OpenOptionsExt};
        fs::create_dir_all(&home)?;
        let path = home.join("instance.lock");
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        if env::args_os().nth(1).as_deref() == Some("--after-update".as_ref()) {
            file.lock()?;
        } else {
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    #[cfg(target_os = "macos")]
                    if let Ok(pid) = fs::read_to_string(&path)
                        && let Ok(pid) = pid.parse()
                        && let Some(app) =
                            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                    {
                        app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
                    }
                    return Ok(());
                }
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        file.set_len(0)?;
        write!(file, "{}", std::process::id())?;
        file
    };
    let mut error = String::new();
    let _ = dictionary::CACHE_PATH.set(home.join("dictionary.db"));
    let mut folder = fs::read_to_string(home.join("library.txt"))
        .ok()
        .map(PathBuf::from);
    #[cfg(all(windows, not(feature = "isolated")))]
    if !home.join("library.txt").exists() {
        folder = home
            .parent()
            .and_then(|root| fs::read_to_string(root.join("Book Reader/library.txt")).ok())
            .map(PathBuf::from);
    }
    #[cfg(feature = "isolated")]
    if home.join("trial.fb2").exists() {
        folder = Some(home.join("library"));
    }
    let lib = folder.take().and_then(|p| {
        match Library::open(&home, &p, None, home.join("library.txt").is_file()) {
            Ok(lib) => Some(lib),
            Err(e) => {
                error = format!("Couldn’t open the library\n{e:#}");
                None
            }
        }
    });
    if let Some(path) = lib.as_ref().and_then(|lib| lib.recovered.as_ref()) {
        error = format!(
            "Your library was damaged. The old index is at {}. HoverLibrary rebuilt the index from available book folders.",
            path.display()
        );
    }
    let look = lib.as_ref().map(Appearance::new).unwrap_or_default();
    let dialog = if lib.is_none() {
        Dialog::Folder
    } else {
        Dialog::None
    };
    let state = |key: &str| {
        lib.as_ref()
            .and_then(|l| {
                l.db.query_row(
                    "SELECT CAST(value AS TEXT) FROM state WHERE key=?",
                    [key],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            })
            .unwrap_or_default()
    };
    let mode = state("mode");
    let width = state("rust_width")
        .parse::<f32>()
        .unwrap_or(1180.)
        .clamp(490., 5000.);
    let height = state("rust_height")
        .parse::<f32>()
        .unwrap_or(800.)
        .clamp(380., 3000.);
    let title = if cfg!(feature = "isolated") {
        "HoverLibrary Rust Trial"
    } else {
        APP_NAME
    };
    let mut viewport = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([width, height])
        .with_min_inner_size([560., 440.])
        .with_decorations(cfg!(target_os = "macos"))
        .with_maximized(mode == "zoomed")
        .with_fullscreen(mode == "full");
    #[cfg(target_os = "macos")]
    {
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(false);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../icon.ico")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        persist_window: false,
        vsync: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            if let Ok(h) = cc.window_handle()
                && let RawWindowHandle::Win32(h) = h.as_raw()
            {
                let _ = WAKE.set(cc.egui_ctx.clone());
                unsafe {
                    SetPropW(h.hwnd.get() as _, MUTEX, 1usize as _);
                    SetWindowSubclass(h.hwnd.get() as _, Some(caption), 1, 0);
                    let margins = windows_sys::Win32::UI::Controls::MARGINS {
                        cxLeftWidth: 0,
                        cxRightWidth: 0,
                        cyTopHeight: 1,
                        cyBottomHeight: 0,
                    };
                    windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(
                        h.hwnd.get() as _,
                        &margins,
                    );
                    let round = 2i32;
                    windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                        h.hwnd.get() as _,
                        33,
                        ptr::addr_of!(round).cast(),
                        4,
                    );
                }
            }
            let ctx = &cc.egui_ctx;
            let mut fonts = FontDefinitions::default();
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .push("Hack".into());
            for (key, bytes) in [
                (
                    "Inter",
                    include_bytes!(concat!(env!("OUT_DIR"), "/Inter-400.ttf")).as_slice(),
                ),
                (
                    "Medium",
                    include_bytes!(concat!(env!("OUT_DIR"), "/Inter-500.ttf")).as_slice(),
                ),
                (
                    "SemiBold",
                    include_bytes!(concat!(env!("OUT_DIR"), "/Inter-600.ttf")).as_slice(),
                ),
                (
                    "Strong",
                    include_bytes!(concat!(env!("OUT_DIR"), "/Inter-700.ttf")).as_slice(),
                ),
                (
                    "Display",
                    include_bytes!(concat!(env!("OUT_DIR"), "/InterDisplay-700.ttf")).as_slice(),
                ),
                (
                    "Regular",
                    include_bytes!("../fonts/OpenSans-Regular.ttf").as_slice(),
                ),
                (
                    "Bold",
                    include_bytes!("../fonts/OpenSans-Bold.ttf").as_slice(),
                ),
                (
                    "Italic",
                    include_bytes!("../fonts/OpenSans-Italic.ttf").as_slice(),
                ),
                (
                    "BoldItalic",
                    include_bytes!("../fonts/OpenSans-BoldItalic.ttf").as_slice(),
                ),
            ] {
                fonts
                    .font_data
                    .insert(key.into(), FontData::from_static(bytes).into());
                let mut family = fonts.families[&FontFamily::Proportional].clone();
                family.insert(0, key.into());
                fonts.families.insert(FontFamily::Name(key.into()), family);
            }
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .insert(0, "Inter".into());
            #[cfg(windows)]
            if let Some(windows) = env::var_os("WINDIR")
                && let Some(bytes) = ["SegoeIcons.ttf", "segmdl2.ttf"].iter().find_map(|name| {
                    fs::read(PathBuf::from(&windows).join("Fonts").join(name)).ok()
                })
            {
                fonts
                    .font_data
                    .insert("Icons".into(), FontData::from_owned(bytes).into());
                fonts
                    .families
                    .insert(FontFamily::Name("Icons".into()), vec!["Icons".into()]);
            }
            for (key, win, mac) in [
                ("Georgia", "georgia.ttf", "Georgia.ttf"),
                ("GeorgiaBold", "georgiab.ttf", "Georgia Bold.ttf"),
                ("ArialItalic", "ariali.ttf", "Arial Italic.ttf"),
                ("ArialBold", "arialbd.ttf", "Arial Bold.ttf"),
            ] {
                let mut family = fonts.families[&FontFamily::Proportional].clone();
                let bytes = if cfg!(target_os = "linux") {
                    fs::read(PathBuf::from("/usr/share/fonts/truetype/msttcorefonts").join(win))
                        .ok()
                } else if cfg!(target_os = "macos") {
                    fs::read(PathBuf::from("/System/Library/Fonts/Supplemental").join(mac)).ok()
                } else {
                    env::var_os("WINDIR")
                        .and_then(|dir| fs::read(PathBuf::from(dir).join("Fonts").join(win)).ok())
                };
                if let Some(bytes) = bytes {
                    fonts
                        .font_data
                        .insert(key.into(), FontData::from_owned(bytes).into());
                    family.insert(0, key.into());
                }
                fonts.families.insert(FontFamily::Name(key.into()), family);
            }
            let mut app = App::new(home, lib, look, dialog, error);
            app.system_icons = fonts.font_data.contains_key("Icons");
            ctx.set_fonts(fonts);
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            ctx.set_theme(Theme::Light);
            ctx.style_mut(|s| {
                s.visuals.override_text_color = Some(BROWN);
                s.visuals.panel_fill = WARM;
                s.visuals.window_fill = CREAM;
                s.visuals.extreme_bg_color = Color32::from_rgb(254, 245, 230);
                s.visuals.window_corner_radius = 18.into();
                s.visuals.selection.bg_fill = Color32::from_rgb(198, 163, 126);
                s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(230, 213, 185);
                s.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(242, 223, 197);
                s.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(203, 177, 146);
                s.spacing.button_padding = vec2(13., 8.);
                s.spacing.item_spacing = vec2(8., 8.);
                for style in [TextStyle::Body, TextStyle::Button] {
                    s.text_styles.insert(style, FontId::proportional(15.));
                }
            });
            Ok(Box::new(app))
        }),
    );
    #[cfg(windows)]
    unsafe {
        CloseHandle(lock);
    }
    if let Err(e) = result {
        let _ = rfd::MessageDialog::new()
            .set_title(APP_NAME)
            .set_description(e.to_string())
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
    Ok(())
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        if self.reader.is_some() {
            let [r, g, b] = self.look.paper;
            Color32::from_rgb(r, g, b)
        } else {
            WARM
        }
        .to_normalized_gamma_f32()
    }

    #[cfg(feature = "isolated")]
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        if self.trial < 3 || !self.home.join("frames").exists() {
            return;
        }
        let now = self.start.elapsed().as_secs_f64();
        let wheel = self
            .ticks
            .last()
            .is_none_or(|last| (now / 0.12).floor() > (last / 0.12).floor());
        self.ticks.push(now);
        if now < 4. {
            if wheel {
                raw.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., -1.),
                    modifiers: Modifiers::NONE,
                });
            }
        } else if !self.home.join("frame_times").exists() {
            let text = self
                .ticks
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            fs::write(self.home.join("frame_times"), text).unwrap();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        #[cfg(feature = "isolated")]
        if self.home.join("trial.fb2").exists() {
            if self.trial == 1 {
                let lib = self.lib.as_mut().unwrap();
                fs::write(self.home.join("ready"), "").unwrap();
                std::thread::sleep(Duration::from_millis(450));
                let paths = [self.home.join("trial.fb2"), self.home.join("trial.epub")];
                let mut result = String::new();
                for path in &paths {
                    let start = Instant::now();
                    lib.import(path).unwrap();
                    result.push_str(&format!("{} ", start.elapsed().as_secs_f64()));
                }
                let start = Instant::now();
                for path in &paths {
                    lib.import(path).unwrap();
                }
                result.push_str(&start.elapsed().as_secs_f64().to_string());
                fs::write(self.home.join("results"), result).unwrap();
                self.start = Instant::now();
                self.reader = Some(Reader::open(lib, 1).unwrap());
            } else if self.trial == 2 {
                let elapsed = self.start.elapsed().as_secs_f64();
                let path = self.home.join("results");
                let mut result = fs::read_to_string(&path).unwrap();
                result.push_str(&format!(" {elapsed}"));
                fs::write(path, result).unwrap();
                fs::write(self.home.join("opened"), "").unwrap();
                self.start = Instant::now();
            } else if self.trial > 2
                && self.start.elapsed().as_millis() >= 750
                && !self.home.join("frames").exists()
                && !self.home.join("probe").exists()
            {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if let Some(reader) = &mut self.reader {
                reader.probe = fs::read_to_string(self.home.join("probe"))
                    .ok()
                    .and_then(|v| v.trim().parse().ok());
            }
            self.trial += 1;
            if self.trial <= 3 {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        #[cfg(feature = "isolated")]
        if self.home.join("smoke").exists() {
            if self.home.join("stop").is_file() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if self.home.join("capture").is_file() {
                let _ = fs::remove_file(self.home.join("capture"));
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            ctx.input(|input| {
                for event in &input.events {
                    if let Event::Screenshot { image, .. } = event {
                        let pixels = image
                            .pixels
                            .iter()
                            .flat_map(|p| p.to_array())
                            .collect::<Vec<_>>();
                        image::save_buffer(
                            self.home.join("screen.png"),
                            &pixels,
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                        fs::write(self.home.join("done"), "").unwrap();
                    }
                }
            });
            ctx.request_repaint_after(Duration::from_millis(75));
        }
        #[cfg(windows)]
        let animate = {
            let mut animations = 1i32;
            unsafe {
                SystemParametersInfoW(0x1042, 0, ptr::addr_of_mut!(animations).cast(), 0);
            }
            cfg!(test) || animations != 0
        };
        #[cfg(target_os = "macos")]
        let animate = cfg!(test)
            || !objc2_app_kit::NSWorkspace::sharedWorkspace()
                .accessibilityDisplayShouldReduceMotion();
        #[cfg(target_os = "linux")]
        let animate = true;
        if let Some((rx, _)) = &self.installing {
            match rx.try_recv() {
                Ok(Ok(())) => {
                    self.installing = None;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                    }
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                result => {
                    self.installing = None;
                    let reason = match result {
                        Ok(Err(error)) => error.to_string(),
                        _ => "The update was interrupted.".to_owned(),
                    };
                    self.error = format!("Couldn’t update HoverLibrary\n{reason}");
                }
            }
        }
        let active = self.error.is_empty()
            && matches!(self.dialog, Dialog::None)
            && self.installing.is_none();
        let screen = ctx.screen_rect();
        let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        #[cfg(not(target_os = "macos"))]
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        #[cfg(target_os = "macos")]
        let maximized = if let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::AppKit(handle) = handle.as_raw()
        {
            let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
            view.window().is_some_and(|w| w.isZoomed())
        } else {
            false
        };
        let focused = ctx.input(|i| i.focused);
        let span = self.tick.elapsed().as_secs_f32().clamp(0.001, 0.04);
        self.tick = Instant::now();
        let hover = ctx.input(|i| i.pointer.hover_pos());
        let mut released = None;
        ctx.input(|i| {
            for event in &i.events {
                if let Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    ..
                } = event
                {
                    if *pressed {
                        self.earlier = self.origin.replace(*pos);
                    } else {
                        released = Some(*pos);
                    }
                }
            }
        });
        let origin = self.origin;
        let tap = move |r: Rect| {
            released.is_some_and(|p| r.contains(p)) && origin.is_some_and(|p| r.contains(p))
        };
        let mut edge_zone = None;
        if !full
            && !maximized
            && let Some(p) = hover
        {
            let row = if p.y < screen.top() + 5. {
                0
            } else if p.y
                >= screen.bottom()
                    - if self.reader.is_some()
                        && p.x >= screen.left() + 5.
                        && p.x < screen.right() - 5.
                    {
                        2.
                    } else {
                        5.
                    }
            {
                2
            } else {
                1
            };
            let column = if p.x < screen.left() + 5. {
                0
            } else if p.x >= screen.right() - 5. {
                2
            } else {
                1
            };
            edge_zone = [
                [
                    Some(ResizeDirection::NorthWest),
                    Some(ResizeDirection::North),
                    Some(ResizeDirection::NorthEast),
                ],
                [
                    Some(ResizeDirection::West),
                    None,
                    Some(ResizeDirection::East),
                ],
                [
                    Some(ResizeDirection::SouthWest),
                    Some(ResizeDirection::South),
                    Some(ResizeDirection::SouthEast),
                ],
            ][row][column];
        }
        if let Some(direction) = edge_zone {
            ctx.set_cursor_icon(match direction {
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            });
            #[cfg(not(target_os = "macos"))]
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
        let mut caption = None;
        let mut moving = false;
        #[cfg(windows)]
        let (snapped, snap_hover, snap_held) = {
            SNAP[3].store(0, Relaxed);
            SNAP[6].store(i32::from(full), Relaxed);
            (
                SNAP[8].swap(-1, Relaxed),
                SNAP[7].load(Relaxed),
                SNAP[5].load(Relaxed),
            )
        };
        #[cfg(unix)]
        let (snapped, snap_hover, snap_held) = (-1, -1, -1);
        let mut drifts: Vec<(LayerId, usize, usize, Vec2)> = vec![];
        let atlas = ctx.fonts(|f| f.texture_atlas());
        if std::sync::Arc::as_ptr(&atlas) as usize != self.atlas {
            self.atlas = std::sync::Arc::as_ptr(&atlas) as usize;
            let mut atlas = atlas.lock();
            let width = atlas.size()[0];
            atlas.allocate((width, 1));
        }
        let icons = self.system_icons;
        let mut controls =
            |ui: &mut Ui, area: Rect, ink: Color32, levels: &mut [f32; 3], live: bool| {
                let lettering = FontId::new(10., FontFamily::Name("Icons".into()));
                let middle = if full {
                    "\u{E73F}"
                } else if maximized {
                    "\u{E923}"
                } else {
                    "\u{E922}"
                };
                for (index, glyph) in ["\u{E921}", middle, "\u{E8BB}"].into_iter().enumerate() {
                    let cell = Rect::from_min_size(
                        area.min + vec2(46. * index as f32, 0.),
                        vec2(46., area.height()),
                    );
                    let r = ui.interact(cell, Id::new(("caption", index)), Sense::click());
                    let hovered =
                        r.hovered() && edge_zone.is_none() || live && snap_hover == index as i32;
                    let held = r.is_pointer_button_down_on() || live && snap_held == index as i32;
                    let target = f32::from(u8::from(hovered));
                    let ease = if animate {
                        1. - (-38. * span).exp()
                    } else {
                        1.
                    };
                    let mut level = levels[index] + (target - levels[index]) * ease;
                    if (level - target).abs() < 0.01 || held {
                        level = target;
                    } else {
                        moving = true;
                    }
                    levels[index] = level;
                    let p = ui.painter();
                    if level > 0. {
                        p.rect_filled(
                            cell,
                            0,
                            if index == 2 {
                                Color32::from_rgba_unmultiplied(
                                    196,
                                    43,
                                    28,
                                    if held {
                                        230
                                    } else {
                                        (255. * level).round() as u8
                                    },
                                )
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    0,
                                    0,
                                    0,
                                    if held {
                                        38
                                    } else {
                                        (22. * level).round() as u8
                                    },
                                )
                            },
                        );
                    }
                    let color = if level > 0.5 && index == 2 {
                        Color32::WHITE
                    } else {
                        let [r, g, b, _] = ink.to_array();
                        Color32::from_rgba_unmultiplied(
                            r,
                            g,
                            b,
                            if hovered || focused { 255 } else { 110 },
                        )
                    };
                    let c = cell.center();
                    let line = Stroke::new(1f32, color);
                    if icons {
                        p.text(c, Align2::CENTER_CENTER, glyph, lettering.clone(), color);
                    } else if index == 0 {
                        p.line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], line);
                    } else if index == 2 {
                        for d in [vec2(5., 5.), vec2(5., -5.)] {
                            p.line_segment([c - d, c + d], line);
                        }
                    } else if full {
                        for sign in [-1., 1.] {
                            let corner = c + vec2(1., -1.) * sign;
                            p.line_segment([corner, c + vec2(5., -5.) * sign], line);
                            p.add(Shape::line(
                                vec![
                                    corner + vec2(0., -4.) * sign,
                                    corner,
                                    corner + vec2(4., 0.) * sign,
                                ],
                                line,
                            ));
                        }
                    } else if maximized {
                        p.rect_stroke(
                            Rect::from_center_size(c + vec2(-1., 1.), Vec2::splat(8.)),
                            1.,
                            line,
                            StrokeKind::Middle,
                        );
                        p.add(Shape::line(
                            vec![
                                c + vec2(-3., -3.),
                                c + vec2(-3., -5.),
                                c + vec2(5., -5.),
                                c + vec2(5., 3.),
                                c + vec2(3., 3.),
                            ],
                            line,
                        ));
                    } else {
                        p.rect_stroke(
                            Rect::from_center_size(c, Vec2::splat(10.)),
                            1.,
                            line,
                            StrokeKind::Middle,
                        );
                    }
                    if tap(cell) && edge_zone.is_none() && live || live && snapped == index as i32 {
                        caption = Some(index);
                    }
                }
                #[cfg(windows)]
                if live && active {
                    let ratio = ui.ctx().pixels_per_point();
                    SNAP[0].store((area.left() * ratio).round() as i32, Relaxed);
                    SNAP[1].store((area.top() * ratio).round() as i32, Relaxed);
                    SNAP[2].store((area.bottom() * ratio).round() as i32, Relaxed);
                    SNAP[4].store((46. * ratio).round() as i32, Relaxed);
                    SNAP[3].store(1, Relaxed);
                }
            };
        let closing = ctx.input(|i| i.viewport().close_requested());
        let menu = Popup::is_any_open(ctx);
        let esc = ctx.input(|i| i.key_pressed(Key::Escape))
            && !self
                .reader
                .as_ref()
                .is_some_and(|r| !r.dictionary.word.is_empty());
        let old = self.look;
        let mut paths = vec![];
        let mut open = None;
        let mut back = false;
        let mut folder = None;
        let mut rename = None;
        let mut delete = None;
        let mut quit = false;
        let mut dismiss = false;
        let mut changed = false;
        let leaves = esc && full && !menu && self.naming.is_none();
        if active && (leaves || ctx.input(|i| i.key_pressed(Key::F11))) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
        }
        if closing && let Some(lib) = &mut self.lib {
            let mode = if full {
                "full"
            } else if maximized {
                "zoomed"
            } else {
                "normal"
            };
            let _ = lib
                .db
                .execute("REPLACE INTO state VALUES('mode',?)", [mode]);
            if mode == "normal" {
                let _ = lib.db.execute(
                    "REPLACE INTO state VALUES('rust_width',?),('rust_height',?)",
                    [screen.width(), screen.height()],
                );
            }
            if let Some(r) = &mut self.reader
                && let Err(e) = r.save(lib)
            {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.dialog = Dialog::Leave(true);
                self.error = format!("{e:#}");
            }
        }
        let [r, g, b] = self.look.paper;
        let fill = if self.reader.is_some() {
            Color32::from_rgb(r, g, b)
        } else {
            WARM
        };
        if let Some((rx, manual)) = &self.checking {
            let result = rx.try_recv();
            if !matches!(result, Err(mpsc::TryRecvError::Empty)) {
                let check = result.unwrap_or_else(|_| UpdateCheck {
                    available: self.updates.as_ref().and_then(|u| u.available.clone()),
                    failed: Some("Couldn’t check"),
                });
                if *manual {
                    let label = if let Some(reason) = check.failed {
                        reason
                    } else if check.available.is_some() {
                        "Update available"
                    } else {
                        "Up to date"
                    };
                    self.update_notice = Some((label, Instant::now() + Duration::from_secs(4)));
                }
                self.updates = Some(check);
                self.checking = None;
            }
        }
        let mut layer = LayerId::background();
        let mut manual = false;
        let mut first_page = false;
        CentralPanel::default()
            .frame(Frame::NONE.fill(fill))
            .show(ctx, |ui| {
                layer = ui.layer_id();
                let Some(lib) = self.lib.as_mut() else { return };
                if let Some(reader) = &mut self.reader {
                    if active && !reader.panel {
                        ctx.memory_mut(|m| m.stop_text_input());
                    }
                    if active && !ctx.wants_keyboard_input() {
                        if esc && !full {
                            if reader.colors != 0 {
                                reader.colors = 0;
                            } else if reader.panel {
                                reader.panel = false
                            } else {
                                back = true;
                            }
                        }
                        if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(Key::Comma)) {
                            reader.panel = !reader.panel;
                        }
                    }
                    let enabled = active && !ctx.wants_keyboard_input();
                    first_page = reader.page_is_new;
                    let inside = hover.filter(|p| screen.contains(*p));
                    let near = snap_hover >= 0 || inside.is_some_and(|p| {
                        p.y < screen.top() + if self.revealed { 64. } else { 40. }
                    });
                    let greeting = reader.greeting && reader.opened.elapsed().as_secs_f32() < 2.5;
                    if greeting {
                        ctx.request_repaint_after(Duration::from_secs_f32(
                            (2.5 - reader.opened.elapsed().as_secs_f32()).max(0.01),
                        ));
                    }
                    let tapped = ctx
                        .input(|i| {
                            i.pointer
                                .primary_pressed()
                                .then(|| i.pointer.interact_pos())
                                .flatten()
                        })
                        .is_some_and(|p| screen.contains(p) && p.y < screen.top() + 40.);
                    let wanted = near || tapped || reader.panel || greeting;
                    if wanted != self.revealed && (tapped || !ctx.input(|i| i.pointer.any_down())) {
                        self.revealed = wanted;
                    }
                    let opacity = ctx.animate_bool_with_time_and_easing(
                        Id::new(("toolbar", reader.id)),
                        self.revealed,
                        if animate { 0.18 } else { 0. },
                        emath::easing::cubic_out,
                    );
                    let settling = reader.opened.elapsed() < Duration::from_millis(500)
                        && ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
                    let covered = edge_zone.is_some()
                        || settling
                        || (self.revealed || opacity > 0.)
                            && ctx
                                .input(|i| i.pointer.latest_pos())
                                .is_some_and(|p| screen.contains(p) && p.y < screen.top() + 48.);
                    if let Err(e) = reader.show(ui, lib, &mut self.look, enabled, animate, covered)
                    {
                        if self.error.is_empty() {
                            self.error = if first_page {
                                format!("Couldn’t open this book\n{e:#}")
                            } else {
                                self.dialog = Dialog::Leave(false);
                                format!("{e:#}")
                            };
                        }
                        if first_page {
                            back = true;
                        }
                    }
                    if first_page {
                        reader.opened = Instant::now();
                    }
                    if let Some((layer, first, last, dy)) = reader.drift.take() {
                        drifts.push((layer, first, last, vec2(0., dy)));
                    }
                    let live = self.revealed || opacity > 0.;
                    {
                        let [r, g, b] = reader.ink;
                        let ink = Color32::from_rgb(r, g, b);
                        let [pr, pg, pb] = self.look.paper;
                        let bar = Rect::from_min_size(screen.min, vec2(screen.width(), 48.));
                        ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                            ui.set_opacity(opacity);
                            let drag = ui.interact(bar, Id::new("bar"), Sense::click_and_drag());
                            if drag.drag_started() && !full && edge_zone.is_none() && live {
                                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                            if drag.double_clicked() && !full && live {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                            }
                            let p = ui.painter();
                            p.rect_filled(bar, 0, Color32::from_rgb(pr, pg, pb));
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(screen.left(), screen.top() + 47.),
                                    vec2(screen.width(), 1.),
                                ),
                                0,
                                Color32::from_rgba_unmultiplied(r, g, b, 36),
                            );
                            let lettering = FontId::new(14., FontFamily::Name("SemiBold".into()));
                            let area = Rect::from_min_max(
                                pos2(
                                    screen.left() + (screen.width() - 520.).clamp(118., 240.),
                                    screen.top(),
                                ),
                                pos2(screen.right() - 240., screen.top() + 48.),
                            );
                            if area.width() > 0. {
                                let mut job = LayoutJob::simple_singleline(
                                    reader.title.clone(),
                                    lettering.clone(),
                                    ink,
                                );
                                job.wrap = text::TextWrapping::truncate_at_width(area.width());
                                let galley = p.layout_job(job);
                                p.galley(area.center() - galley.size() / 2., galley, ink);
                            }
                            for (name, place, glyph, tip) in [
                                (
                                    "back",
                                    Rect::from_min_size(pos2(10., 8.), vec2(96., 32.)),
                                    "",
                                    "",
                                ),
                                (
                                    "appearance",
                                    Rect::from_min_size(
                                        pos2(screen.right() - 228., 8.),
                                        vec2(42., 32.),
                                    ),
                                    "\u{E713}",
                                    "Reading Appearance (Ctrl+,)",
                                ),
                                (
                                    "expand",
                                    Rect::from_min_size(
                                        pos2(screen.right() - 182., 8.),
                                        vec2(36., 32.),
                                    ),
                                    "\u{E740}",
                                    "Full Screen (F11)",
                                ),
                            ] {
                                if name == "expand" && full {
                                    continue;
                                }
                                let place = place.translate(screen.min.to_vec2());
                                let mut response =
                                    ui.interact(place, Id::new(name), Sense::click());
                                if !tip.is_empty() {
                                    response = response.on_hover_text(tip);
                                }
                                let glow = ctx.animate_bool_with_time_and_easing(
                                    response.id.with("glow"),
                                    response.hovered() && edge_zone.is_none(),
                                    if animate { 0.12 } else { 0. },
                                    emath::easing::cubic_out,
                                );
                                let press = ctx.animate_bool_with_time_and_easing(
                                    response.id.with("press"),
                                    response.is_pointer_button_down_on(),
                                    if animate { 0.06 } else { 0. },
                                    emath::easing::cubic_out,
                                );
                                let shrink = if animate { 1. - 0.035 * press } else { 1. };
                                let place =
                                    Rect::from_center_size(place.center(), place.size() * shrink);
                                if glow > 0. || press > 0. {
                                    ui.painter().rect_filled(
                                        place,
                                        9,
                                        Color32::from_rgba_unmultiplied(
                                            r,
                                            g,
                                            b,
                                            (26. * glow + 30. * press).round() as u8,
                                        ),
                                    );
                                }
                                if name == "back" {
                                    let label = ui.painter().layout_no_wrap(
                                        " Library".into(),
                                        FontId::new(14., FontFamily::Name("Medium".into())),
                                        ink,
                                    );
                                    let total = 10. + label.size().x;
                                    let x = place.left() + 8. + (place.width() - 20. - total) / 2.;
                                    let y = place.center().y - 7.;
                                    ui.painter().add(Shape::line(
                                        vec![
                                            pos2(x + 7.5 * shrink, y + 1.5),
                                            pos2(x + 2., y + 7.),
                                            pos2(x + 7.5 * shrink, y + 12.5),
                                        ],
                                        Stroke::new(2f32, ink),
                                    ));
                                    ui.painter().galley(
                                        pos2(x + 10., place.center().y - label.size().y / 2.),
                                        label,
                                        ink,
                                    );
                                } else if icons {
                                    ui.painter().text(
                                        place.center(),
                                        Align2::CENTER_CENTER,
                                        glyph,
                                        FontId::new(
                                            if name == "appearance" { 16. } else { 14. },
                                            FontFamily::Name("Icons".into()),
                                        ),
                                        ink,
                                    );
                                } else if name == "appearance" {
                                    let center = place.center();
                                    let rim = (0..32).map(|i| {
                                        let angle = (i as f32 - 0.5) * std::f32::consts::TAU / 32.;
                                        center + Vec2::angled(angle) * if i % 4 < 2 { 7.5 } else { 5.8 }
                                    }).collect();
                                    ui.painter().add(Shape::closed_line(rim, Stroke::new(1.2f32, ink)));
                                    ui.painter().circle_stroke(center, 2.6, Stroke::new(1.2f32, ink));
                                } else {
                                    for sign in [-1., 1.] {
                                        let corner = place.center() + vec2(6., -6.) * sign;
                                        ui.painter().line_segment([place.center(), corner], Stroke::new(1.3f32, ink));
                                        ui.painter().add(Shape::line(vec![corner - vec2(5., 0.) * sign, corner, corner + vec2(0., 5.) * sign], Stroke::new(1.3f32, ink)));
                                    }
                                }
                                if tap(response.rect) && active && edge_zone.is_none() && live {
                                    match name {
                                        "back" => back = true,
                                        "appearance" => reader.panel = !reader.panel,
                                        _ => {
                                            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true))
                                        }
                                    }
                                }
                            }
                            controls(
                                ui,
                                Rect::from_min_size(
                                    pos2(screen.right() - 138., screen.top()),
                                    vec2(138., 48.),
                                ),
                                ink,
                                &mut self.levels,
                                live,
                            );
                        });
                    }
                    let presence = ctx.animate_bool_with_time_and_easing(
                        Id::new(("panel", reader.id)),
                        reader.panel,
                        if animate { 0.155 } else { 0. },
                        emath::easing::cubic_out,
                    );
                    if reader.panel {
                        let umber = Color32::from_rgb(58, 47, 37);
                        let caption = Color32::from_rgb(101, 83, 63);
                        let link = Color32::from_rgb(128, 76, 45);
                        let field = Color32::from_rgb(255, 248, 236);
                        let x = (screen.right() - 207. - 178.)
                            .clamp(screen.left(), (screen.right() - 356.).max(screen.left()));
                        let gear = Rect::from_min_size(
                            pos2(screen.right() - 228., screen.top() + 8.),
                            vec2(42., 32.),
                        );
                        let response = Area::new(Id::new("appearance"))
                            .fixed_pos(pos2(x, screen.top() + 44.))
                            .order(Order::Foreground)
                            .interactable(reader.panel)
                            .show(ctx, |ui| {
                                ui.set_opacity(if reader.panel {
                                    0.1 + 0.9 * presence
                                } else {
                                    presence
                                });
                                let visuals = ui.visuals_mut();
                                visuals.override_text_color = Some(umber);
                                for (state, alpha) in [
                                    (&mut visuals.widgets.inactive, 0),
                                    (&mut visuals.widgets.hovered, 26),
                                    (&mut visuals.widgets.active, 56),
                                ] {
                                    state.weak_bg_fill =
                                        Color32::from_rgba_unmultiplied(103, 65, 33, alpha);
                                    state.bg_stroke = Stroke::NONE;
                                    state.expansion = 0.;
                                    state.corner_radius = 9.into();
                                }
                                visuals.widgets.inactive.bg_fill = Color32::from_rgb(220, 205, 182);
                                visuals.widgets.hovered.bg_fill = Color32::from_rgb(255, 249, 239);
                                visuals.widgets.active.bg_fill = Color32::from_rgb(255, 249, 239);
                                visuals.widgets.hovered.fg_stroke = Stroke::new(1f32, Color32::from_rgb(175, 146, 115));
                                visuals.widgets.active.fg_stroke = Stroke::new(2f32, Color32::from_rgb(167, 100, 55));
                                visuals.selection.bg_fill = Color32::from_rgb(145, 93, 61);
                                visuals.slider_trailing_fill = true;
                                ui.spacing_mut().slider_rail_height = 5.;
                                ui.spacing_mut().item_spacing = vec2(8., 8.);
                                Frame::NONE
                                    .fill(Color32::from_rgb(244, 234, 219))
                                    .stroke(Stroke::new(1f32, Color32::from_rgb(206, 191, 168)))
                                    .corner_radius(20)
                                    .shadow(epaint::Shadow {
                                        offset: [0, 5],
                                        blur: 26,
                                        spread: 0,
                                        color: Color32::from_rgba_unmultiplied(41, 28, 14, 46),
                                    })
                                    .inner_margin(Margin {
                                        left: 18,
                                        right: 18,
                                        top: 14,
                                        bottom: 12,
                                    })
                                    .show(ui, |ui| {
                                        ui.set_width(320.);
                                        let small = |text: &str, size: f32, color: Color32, weight: &str| {
                                            RichText::new(text)
                                                .font(FontId::new(size, FontFamily::Name(weight.into())))
                                                .color(color)
                                        };
                                        if reader.colors == 0 {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new("Appearance")
                                                        .font(FontId::new(
                                                            18.,
                                                            FontFamily::Name("SemiBold".into()),
                                                        ))
                                                        .color(umber),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(Button::new(small("Done", 13., link, "SemiBold")))
                                                            .clicked()
                                                        {
                                                            reader.panel = false;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                for (name, paper, ink) in THEMES {
                                                    ui.vertical(|ui| {
                                                        ui.spacing_mut().item_spacing.y = 6.;
                                                        let chosen = self.look.paper == paper
                                                            && self.look.ink == ink;
                                                        let r = ui
                                                            .add_sized(
                                                                [74., 48.],
                                                                Button::new(
                                                                    RichText::new("Aa")
                                                                        .font(FontId::new(
                                                                            21.,
                                                                            FontFamily::Name(
                                                                                "SemiBold".into(),
                                                                            ),
                                                                        ))
                                                                        .color(Color32::from_rgb(
                                                                            ink[0], ink[1], ink[2],
                                                                        )),
                                                                )
                                                                .fill(Color32::from_rgb(
                                                                    paper[0], paper[1], paper[2],
                                                                ))
                                                                .stroke(if chosen {
                                                                    Stroke::new(
                                                                        3f32,
                                                                        Color32::from_rgb(146, 87, 49),
                                                                    )
                                                                } else {
                                                                    Stroke::NONE
                                                                })
                                                                .corner_radius(11),
                                                            )
                                                            .on_hover_text(name);
                                                        if r.clicked() {
                                                            self.look.paper = paper;
                                                            self.look.ink = ink;
                                                        }
                                                        ui.add_sized(
                                                            [74., 14.],
                                                            Label::new(small(name, 12., caption, "Inter")),
                                                        );
                                                    });
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                for (page, label, color) in [
                                                    (1u8, "Page color   ›", self.look.paper),
                                                    (2, "Text color   ›", self.look.ink),
                                                ] {
                                                    let r = ui.add_sized(
                                                        [156., 30.],
                                                        Button::new(small(
                                                            &format!("      {label}"),
                                                            13.,
                                                            Color32::from_rgb(68, 51, 36),
                                                            "Medium",
                                                        ))
                                                        .fill(field)
                                                        .corner_radius(9),
                                                    );
                                                    let chip = Rect::from_center_size(
                                                        pos2(r.rect.left() + 21., r.rect.center().y),
                                                        vec2(17., 17.),
                                                    );
                                                    ui.painter().circle(
                                                        chip.center(),
                                                        8.5,
                                                        Color32::from_rgb(color[0], color[1], color[2]),
                                                        Stroke::new(
                                                            1f32,
                                                            Color32::from_rgba_unmultiplied(58, 47, 37, 60),
                                                        ),
                                                    );
                                                    if r.clicked() {
                                                        reader.colors = page;
                                                    }
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label(small("Text size", 14., umber, "Medium"));
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        for (text, size, step, tip) in [
                                                            ("A", 20., 5, "Increase (+) or Ctrl+wheel"),
                                                            ("", 13., 0, "Reset text size (Ctrl+0)"),
                                                            ("A", 14., -5, "Decrease (−) or Ctrl+wheel"),
                                                        ] {
                                                            let enabled = step == 0
                                                                || step < 0 && self.look.zoom > 75
                                                                || step > 0 && self.look.zoom < 200;
                                                            let label = if step == 0 {
                                                                format!("{}%", self.look.zoom)
                                                            } else {
                                                                text.to_owned()
                                                            };
                                                            let r = ui
                                                                .add_enabled(
                                                                    enabled,
                                                                    Button::new(small(
                                                                        &label,
                                                                        size,
                                                                        if enabled {
                                                                            if step == 0 { link } else { Color32::from_rgb(68, 51, 36) }
                                                                        } else {
                                                                            Color32::from_rgb(167, 154, 137)
                                                                        },
                                                                        if step == 0 { "SemiBold" } else { "Medium" },
                                                                    ))
                                                                    .fill(if step == 0 {
                                                                        Color32::TRANSPARENT
                                                                    } else {
                                                                        field
                                                                    })
                                                                    .corner_radius(9)
                                                                    .min_size(vec2(
                                                                        if step == 0 { 62. } else { 54. },
                                                                        34.,
                                                                    )),
                                                                )
                                                                .on_hover_text(tip);
                                                            if r.clicked() {
                                                                self.look.zoom = if step == 0 {
                                                                    100
                                                                } else {
                                                                    (self.look.zoom + step).clamp(75, 200)
                                                                };
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label(small("Side margins", 14., umber, "Medium"));
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(Button::new(small("Reset", 13., link, "SemiBold")))
                                                            .on_hover_text("Restore both margins")
                                                            .clicked()
                                                        {
                                                            self.look.margins = [-1, -1];
                                                        }
                                                    },
                                                );
                                            });
                                            let width = screen.width();
                                            let low = ((2000. / width).ceil() as i32).max(2);
                                            let high = (((width - 360.) * 50. / width) as i32).min(40).max(low);
                                            for (i, name) in ["Left", "Right"].into_iter().enumerate() {
                                                ui.horizontal(|ui| {
                                                    ui.add_sized(
                                                        [42., 26.],
                                                        Label::new(small(name, 12., caption, "Inter")),
                                                    );
                                                    let margin = self.look.margins[i];
                                                    let mut value = if margin < 0 {
                                                        ((width - 960.).max(64.) * 50. / width).round() as i32
                                                    } else {
                                                        margin
                                                    };
                                                    ui.spacing_mut().slider_width = 214.;
                                                    let r = ui.add(
                                                        Slider::new(&mut value, low..=high)
                                                            .show_value(false),
                                                    );
                                                    if r.drag_stopped() || r.changed() && !r.dragged() {
                                                        self.look.margins[i] = value;
                                                    }
                                                    let shown = if r.dragged() {
                                                        format!("{value}%")
                                                    } else if margin < 0 {
                                                        "Auto".into()
                                                    } else {
                                                        format!("{margin}%")
                                                    };
                                                    if ui
                                                        .add(
                                                            Button::new(small(&shown, 13., link, "SemiBold"))
                                                                .min_size(vec2(48., 26.)),
                                                        )
                                                        .on_hover_text(format!(
                                                            "Reset {} margin",
                                                            name.to_lowercase()
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.look.margins[i] = -1;
                                                    }
                                                });
                                            }
                                            if ui.checkbox(&mut reader.dictionary.enabled,small("Enable hover lookup (Alt+X)",14.,umber,"SemiBold")).changed()
                                                && let Err(e)=lib.db.execute("REPLACE INTO state VALUES('hover_lookup',?)",[i32::from(reader.dictionary.enabled)]) {
                                                self.error=e.to_string();
                                            }
                                            if ui
                                                .add_sized(
                                                    [320., 26.],
                                                    Button::new(small("Restore Defaults", 13., link, "SemiBold")),
                                                )
                                                .clicked()
                                            {
                                                self.look = Appearance::default();
                                            }
                                        } else {
                                            let editing_page = reader.colors == 1;
                                            ui.spacing_mut().item_spacing = vec2(6., 6.);
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add(Button::new(small("‹  Back", 13., link, "SemiBold")))
                                                    .clicked()
                                                {
                                                    reader.colors = 0;
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(Button::new(small("Reset", 13., link, "SemiBold")))
                                                            .clicked()
                                                        {
                                                            if editing_page {
                                                                self.look.paper = THEMES[0].1;
                                                            } else {
                                                                self.look.ink = THEMES[0].2;
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.painter().text(
                                                pos2(ui.min_rect().center().x, ui.min_rect().top() + 13.),
                                                Align2::CENTER_CENTER,
                                                if editing_page { "Page color" } else { "Text color" },
                                                FontId::new(18., FontFamily::Name("SemiBold".into())),
                                                umber,
                                            );
                                            let [pr, pg, pb] = self.look.paper;
                                            let [ir, ig, ib] = self.look.ink;
                                            let (preview, _) =
                                                ui.allocate_exact_size(vec2(320., 42.), Sense::hover());
                                            ui.painter().rect_filled(
                                                preview,
                                                10,
                                                Color32::from_rgb(pr, pg, pb),
                                            );
                                            ui.painter().text(
                                                preview.center(),
                                                Align2::CENTER_CENTER,
                                                "Aa",
                                                FontId::proportional(22.),
                                                Color32::from_rgb(ir, ig, ib),
                                            );
                                            for row in [
                                                [
                                                    0xF7F3EA, 0xF8E6D4, 0xF5E9BF, 0xE2ECD4, 0xD3E8E1,
                                                    0xDDE9F3, 0xE4E1F1, 0xF3DDE0,
                                                ],
                                                [
                                                    0xD3D2CC, 0xDCB998, 0xDCC887, 0xB3C79D, 0x93BEB4,
                                                    0xA4BAD1, 0xB5AFD3, 0xDCAAAF,
                                                ],
                                                [
                                                    0x888983, 0xAA724D, 0xA38A48, 0x779058, 0x4B8C7F,
                                                    0x5C80AB, 0x8175A3, 0xAC6372,
                                                ],
                                                [
                                                    0x26292B, 0x483222, 0x534224, 0x31452B, 0x193F3A,
                                                    0x253950, 0x3B334E, 0x522C37,
                                                ],
                                            ] {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.;
                                                    for hex in row {
                                                        let rgb = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
                                                        let r = ui
                                                            .add_sized(
                                                                [37., 30.],
                                                                Button::new("")
                                                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                                                    .stroke(Stroke::new(
                                                                        1f32,
                                                                        Color32::from_rgba_unmultiplied(73, 53, 25, 35),
                                                                    ))
                                                                    .corner_radius(7),
                                                            )
                                                            .on_hover_text(format!("#{hex:06X}"));
                                                        if r.clicked() {
                                                            if editing_page {
                                                                self.look.paper = rgb;
                                                            } else {
                                                                self.look.ink = rgb;
                                                            }
                                                        }
                                                    }
                                                });
                                            }
                                            ui.horizontal(|ui| {
                                                let color = if editing_page {
                                                    &mut self.look.paper
                                                } else {
                                                    &mut self.look.ink
                                                };
                                                for (name, value) in ["R", "G", "B"].into_iter().zip(color.iter_mut()) {
                                                    ui.label(small(name, 14., umber, "Medium"));
                                                    ui.add_sized(
                                                        [76., 28.],
                                                        DragValue::new(value).range(0..=255),
                                                    );
                                                }
                                            });
                                            let light = [self.look.paper, self.look.ink].map(|rgb| {
                                                let [r, g, b] = rgb.map(|v| {
                                                    let n = v as f32 / 255.;
                                                    if n <= 0.04045 {
                                                        n / 12.92
                                                    } else {
                                                        ((n + 0.055) / 1.055).powf(2.4)
                                                    }
                                                });
                                                0.05 + 0.2126 * r + 0.7152 * g + 0.0722 * b
                                            });
                                            let contrast = light[0].max(light[1]) / light[0].min(light[1]);
                                            ui.horizontal(|ui| {
                                                ui.label(small(
                                                    &format!(
                                                        "{}   {contrast:.2} : 1",
                                                        if contrast < 4.5 { "Low contrast" } else { "Contrast" }
                                                    ),
                                                    12.,
                                                    caption,
                                                    "Inter",
                                                ));
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(Button::new(small("Auto text", 13., link, "SemiBold")))
                                                            .clicked()
                                                        {
                                                            self.look.ink = [
                                                                THEMES[0].2,
                                                                [255, 248, 236],
                                                                [255, 254, 251],
                                                                [4, 4, 4],
                                                            ]
                                                            .into_iter()
                                                            .find(|rgb| {
                                                                let [level] = [*rgb].map(|rgb| {
                                                                    let [r, g, b] = rgb.map(|v| {
                                                                        let n = v as f32 / 255.;
                                                                        if n <= 0.04045 {
                                                                            n / 12.92
                                                                        } else {
                                                                            ((n + 0.055) / 1.055).powf(2.4)
                                                                        }
                                                                    });
                                                                    0.05 + 0.2126 * r + 0.7152 * g + 0.0722 * b
                                                                });
                                                                level.max(light[0]) / level.min(light[0]) >= 4.5
                                                            })
                                                            .unwrap_or([4, 4, 4]);
                                                        }
                                                    },
                                                );
                                            });
                                        }
                                    });
                            });
                        if reader.panel
                            && released.is_some_and(|p| {
                                !response.response.rect.contains(p) && !gear.contains(p)
                            })
                            && origin.is_some_and(|p| !response.response.rect.contains(p))
                            && !Popup::is_any_open(ctx)
                        {
                            reader.panel = false;
                        }
                        if !reader.panel {
                            reader.colors = 0;
                        }
                    }
                    return;
                }
                if active {
                    paths = ctx.input(|i| {
                        i.raw
                            .dropped_files
                            .iter()
                            .filter_map(|f| f.path.clone())
                            .collect()
                    });
                }
                let narrow = screen.width() < 1080.;
                let header = if narrow { 138. } else { 96. };
                let drag = ui.interact(
                    Rect::from_min_size(screen.min, vec2(screen.width(), header)),
                    Id::new("caption-bar"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() && !full && edge_zone.is_none() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let settled = self.start.elapsed() > Duration::from_millis(500);
                if drag.double_clicked() && !full && settled {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                controls(
                    ui,
                    Rect::from_min_size(pos2(screen.right() - 138., screen.top()), vec2(138., 32.)),
                    Color32::from_rgb(46, 40, 35),
                    &mut self.levels,
                    true,
                );
                if self.launch < Entrance::DURATION {
                    self.launch = if !animate || !active || ctx.input(|i| {
                        i.pointer.any_pressed() || !i.raw.dropped_files.is_empty()
                            || i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. } | Event::MouseWheel { .. }))
                    }) {
                        Entrance::DURATION
                    } else {
                        ctx.request_repaint();
                        (self.launch + span).min(Entrance::DURATION)
                    };
                    ui.set_opacity(Entrance::new(self.launch, 0).label);
                }
                let umber = Color32::from_rgb(58, 47, 37);
                let dust = Color32::from_rgb(97, 84, 67);
                let brown = Color32::from_rgb(138, 90, 59);
                let heading = ui.painter().text(
                    pos2(screen.left() + 39., screen.top() + 58.),
                    Align2::LEFT_CENTER,
                    "Library",
                    FontId::new(34., FontFamily::Name("Display".into())),
                    umber,
                );
                let garden = self.garden.get_or_insert_with(|| {
                    let today = lib.db.query_row(
                        "SELECT CAST(strftime('%Y%m%d','now','localtime') AS INTEGER)",
                        [], |row| row.get(0)
                    ).unwrap_or_default();
                    Garden::new(&self.home, today)
                });
                let width = (screen.right() - 350. - heading.right()).min(138.);
                if width > 28. {
                    garden.elapsed = if animate { (garden.elapsed + span).min(4.) } else { 4. };
                    let t = garden.elapsed;
                    if t < 4. {
                        ctx.request_repaint();
                    }
                    let p = ui.painter();
                    let base = pos2(heading.right() + 14., screen.top() + 75.);
                    let green = Color32::from_rgb(95, 126, 87);
                    let sage = Color32::from_rgb(143, 159, 105);
                    let gold = Color32::from_rgb(217, 151, 59);
                    let rose = Color32::from_rgb(194, 103, 81);
                    for (i, (x, height, petals)) in [
                        (8., 18., Some(gold)), (23., 26., Some(rose)),
                        (38., 16., None), (60., 39., None),
                        (80., 14., None), (94., 24., Some(gold)),
                        (109., 34., None), (128., 17., Some(rose)),
                    ].into_iter().enumerate() {
                        let tree = height > 30.;
                        if x + if tree { 16. } else { 8. } > width { continue; }
                        let phase = x / 138.;
                        let progress = ((t - phase * 0.65) / 2.4).clamp(0., 1.);
                        let ease = progress * progress * (3. - 2. * progress);
                        let age = garden.days as f32 - if garden.growing { 1. - ease } else { 0. };
                        let size = (0.38 + 0.62 * age / (age + 6. + i as f32)) * age.min(1.);
                        if size < 0.04 { continue; }
                        let root = base + vec2(x, 0.);
                        let sway = (t * 3. - phase * 4.).sin() * (1. - t / 4.).powi(2) * 2.5;
                        let tip = root + vec2(sway + (x * 0.7).sin() * 2., -height) * size;
                        p.line_segment([root, tip], Stroke::new(if tree { 3. * size } else { 1.3 }, if tree { brown } else { green }));
                        if tree {
                            for (dx, dy, radius, color) in [
                                (-6., 4., 8., green), (6., 3., 8., sage),
                                (0., -5., 10., Color32::from_rgb(119, 147, 91)),
                                (-3., -8., 5., sage)
                            ] {
                                p.circle_filled(tip + vec2(dx, dy) * size, radius * size, color);
                            }
                            continue;
                        }
                        for j in 0..if petals.is_some() { 2 } else { 4 } {
                            let side = if j % 2 == 0 { -1. } else { 1. };
                            let a = root.lerp(tip, 0.14 + j as f32 * 0.19);
                            let b = a + vec2(side * 7., -6.) * size;
                            let mid = a.lerp(b, 0.5);
                            let d = vec2(1.7, side * 2.) * size;
                            p.add(Shape::convex_polygon(vec![a, mid + d, b, mid - d], if side < 0. { green } else { sage }, Stroke::NONE));
                        }
                        if let Some(color) = petals {
                            let bloom = size * (0.65 + 0.35 * (age / 5.).min(1.));
                            for k in 0..5 {
                                let offset = Vec2::angled(k as f32 * std::f32::consts::TAU / 5. - 1.57);
                                p.circle_filled(tip + offset * (3.6 * bloom), 2.9 * bloom, color);
                            }
                            p.circle_filled(tip, 2.4 * bloom, CREAM);
                        }
                    }
                }
                let now = Instant::now();
                let available = self.updates.as_ref().and_then(|u| u.available.as_ref());
                let installing = self.installing.as_ref().map(|(_, done)| done.load(Relaxed));
                let mut done = installing.unwrap_or(0) as f32;
                if animate {
                    done = ctx.animate_value_with_time(Id::new("update progress"), done, 0.25);
                }
                let check_label = if self.checking.as_ref().is_some_and(|(_, manual)| *manual) {
                    "Checking…"
                } else if let Some((label, until)) = self.update_notice && until > now {
                    ctx.request_repaint_after(until - now);
                    label
                } else {
                    "Check for updates"
                };
                let right = if narrow { screen.right() - 40. } else { screen.right() - 340. };
                let y = screen.top() + if narrow { 107. } else { 61. };
                let check = Rect::from_center_size(pos2(right - 88., y), vec2(176., 34.));
                let update = Rect::from_center_size(pos2(check.left() - 102., y), vec2(176., 42.));
                ui.painter().text(
                    pos2(if available.is_some() { update.left() - 18. } else { check.left() - 12. }, y),
                    Align2::RIGHT_CENTER,
                    concat!("v", env!("CARGO_PKG_VERSION")),
                    FontId::new(13., FontFamily::Name("Medium".into())),
                    dust,
                );

                for (name, place) in [
                    ("check", check),
                    ("update", update),
                    (
                        "folder",
                        Rect::from_min_size(
                            pos2(screen.right() - 324., screen.top() + 44.),
                            vec2(140., 34.),
                        ),
                    ),
                    (
                        "add",
                        Rect::from_min_size(
                            pos2(screen.right() - 172., screen.top() + 44.),
                            vec2(132., 34.),
                        ),
                    ),
                ] {
                    if name == "update" && available.is_none() {
                        continue;
                    }
                    let response = ui.interact(place, Id::new(name), Sense::click());
                    let response = if name == "folder" {
                        response.on_hover_text(format!(
                            "{}\nCopy to an empty folder or open another library.",
                            lib.folder.display()
                        ))
                    } else if name == "update" {
                        response.on_hover_text("Download the signed update and restart HoverLibrary in this folder.")
                    } else if name == "check" {
                        response.on_hover_text("Check GitHub for a newer version of HoverLibrary.")
                    } else {
                        response
                    };
                    let glow = ctx.animate_bool_with_time_and_easing(
                        response.id.with("glow"),
                        response.hovered() && edge_zone.is_none(),
                        if animate { 0.12 } else { 0. },
                        emath::easing::cubic_out,
                    );
                    let press = ctx.animate_bool_with_time_and_easing(
                        response.id.with("press"),
                        response.is_pointer_button_down_on(),
                        if animate { 0.06 } else { 0. },
                        emath::easing::cubic_out,
                    );
                    let place = Rect::from_center_size(
                        place.center(),
                        place.size() * if animate { 1. - 0.035 * press } else { 1. },
                    );
                    let p = ui.painter();
                    let filled = name == "add";
                    if filled {
                        p.rect_filled(place, 17, brown);
                    } else if name == "update" {
                        p.rect_filled(place, 14, CREAM);
                        if installing.is_some() {
                            let mut filled = place;
                            filled.set_width(place.width() * done / 100.);
                            p.with_clip_rect(filled).rect_filled(place, 14, Color32::from_rgb(226, 202, 166));
                        }
                    }
                    if glow > 0. || press > 0. {
                        let tint = if filled { [255, 248, 236] } else { [103, 65, 33] };
                        p.rect_filled(
                            place,
                            if filled { 17 } else if name == "update" { 14 } else { 9 },
                            Color32::from_rgba_unmultiplied(
                                tint[0],
                                tint[1],
                                tint[2],
                                (26. * glow + 30. * press).round() as u8,
                            ),
                        );
                    }
                    let lettering = FontId::new(14., FontFamily::Name("SemiBold".into()));
                    if filled {
                        let label =
                            p.layout_no_wrap(" Add Book".into(), lettering, CREAM);
                        let x = place.center().x - (14. + label.size().x) / 2.;
                        let y = place.center().y;
                        for [a, b] in [[vec2(7., -5.5), vec2(7., 5.5)], [vec2(1.5, 0.), vec2(12.5, 0.)]] {
                            p.line_segment(
                                [pos2(x, y) + a, pos2(x, y) + b],
                                Stroke::new(2f32, Color32::from_rgb(255, 248, 236)),
                            );
                        }
                        p.galley(pos2(x + 14., y - label.size().y / 2.), label, CREAM);
                    } else if name == "check" {
                        let ink = Color32::from_rgb(116, 71, 44);
                        let text = p.layout_no_wrap(check_label.to_owned(), lettering, ink);
                        let start = place.center().x - (text.size().x + 22.) / 2.;
                        let center = pos2(start + 7., y);
                        if icons {
                            p.text(center, Align2::CENTER_CENTER, "\u{E72C}",
                                FontId::new(14., FontFamily::Name("Icons".into())), ink);
                        } else {
                            let arc = (0..=28).map(|i| center + Vec2::angled(0.15 + i as f32 * 0.19) * 6.).collect();
                            p.add(Shape::line(arc, Stroke::new(1.3f32, ink)));
                            p.add(Shape::line(vec![center + vec2(0., -4.), center + vec2(4.5, -4.), center + vec2(4.5, -8.)], Stroke::new(1.3f32, ink)));
                        }
                        p.galley(pos2(start + 22., y - text.size().y / 2.), text, ink);
                    } else if name == "update" {
                        if let Some(version) = available {
                            let p = p.with_clip_rect(place);
                            p.text(place.center() - vec2(0., 9.), Align2::CENTER_CENTER,
                                match installing {
                                    None => format!("v{version} available"),
                                    Some(0) => "Preparing…".into(),
                                    Some(..90) => "Downloading…".into(),
                                    _ => "Installing…".into(),
                                },
                                FontId::proportional(12.), dust);
                            p.text(place.center() + vec2(0., 8.), Align2::CENTER_CENTER,
                                if installing.is_some() { format!("{done:.0}%") } else { "Update and restart".into() }, lettering, Color32::from_rgb(116, 71, 44));
                        }
                    } else {
                        p.text(
                            place.center(),
                            Align2::CENTER_CENTER,
                            "Library Folder…",
                            lettering,
                            Color32::from_rgb(116, 71, 44),
                        );
                    }
                    if tap(response.rect) && active && edge_zone.is_none() {
                        if name == "check" {
                            manual = true;
                        } else if name == "update" {
                            if let Some(version) = available.cloned() && self.checking.is_none() && self.naming.is_none() && !closing {
                                let wake = ctx.clone();
                                let (tx, rx) = mpsc::channel();
                                let progress = Arc::new(AtomicU32::new(0));
                                let seen = progress.clone();
                                if std::thread::Builder::new().spawn(move || {
                                    let _ = tx.send(UpdateCheck::install(&version, None, &|done| {
                                        if seen.swap(done, Relaxed) != done {
                                            wake.request_repaint();
                                        }
                                    }));
                                    wake.request_repaint();
                                }).is_ok() {
                                    self.installing = Some((rx, progress));
                                } else {
                                    self.error = "Couldn’t start the update.".into();
                                }
                                ctx.request_repaint();
                            }
                        } else if filled {
                            let mut picker = rfd::FileDialog::new()
                                .set_parent(frame)
                                .add_filter("Books", &["epub", "fb2"]);
                            if let Ok(last) = lib.db.query_row(
                                "SELECT value FROM state WHERE key='folder'",
                                [],
                                |r| r.get::<_, String>(0),
                            ) {
                                picker = picker.set_directory(last);
                            }
                            if let Some(files) = picker.pick_files() {
                                paths = files;
                            }
                        } else {
                            self.dialog = Dialog::Folder;
                        }
                    }
                }
                let view = Rect::from_min_max(screen.min + vec2(16., header), screen.max);
                if lib.books.is_empty() {
                    let middle = pos2(view.center().x - 8., view.center().y - 70.);
                    let p = ui.painter();
                    let stroke = Stroke::new(3.5f32, Color32::from_rgb(174, 156, 126));
                    for side in [-1f32, 1.] {
                        let mut leaf = vec![];
                        for n in 0..=12 {
                            let t = n as f32 / 12.;
                            let u = 1. - t;
                            leaf.push(
                                middle
                                    + vec2(
                                        3. * u * u * t * side * 12.
                                            + 3. * u * t * t * side * 30.
                                            + t * t * t * side * 43.,
                                        u * u * u * -24.
                                            + 3. * u * u * t * -35.
                                            + 3. * u * t * t * -35.
                                            + t * t * t * -28.,
                                    ),
                            );
                        }
                        for n in 0..=12 {
                            let t = n as f32 / 12.;
                            let u = 1. - t;
                            leaf.push(
                                middle
                                    + vec2(
                                        u * u * u * side * 43.
                                            + 3. * u * u * t * side * 30.
                                            + 3. * u * t * t * side * 12.,
                                        u * u * u * 26.
                                            + 3. * u * u * t * 19.
                                            + 3. * u * t * t * 19.
                                            + t * t * t * 30.,
                                    ),
                            );
                        }
                        p.add(Shape::line(leaf, stroke));
                    }
                    p.line_segment([middle + vec2(0., -24.), middle + vec2(0., 30.)], stroke);
                    p.text(
                        middle + vec2(0., 73.),
                        Align2::CENTER_CENTER,
                        "No Books Yet",
                        FontId::new(21., FontFamily::Name("Strong".into())),
                        umber,
                    );
                    p.text(
                        middle + vec2(0., 102.),
                        Align2::CENTER_CENTER,
                        "Click Add Book, or drop EPUB and FB2 files here.",
                        FontId::proportional(14.),
                        dust,
                    );
                    return;
                }
                let room = (view.width() - 14.).floor().max(204.);
                let cols = ((room / 204.).floor() as usize).max(1);
                let cell = (room / cols as f32).floor();
                let count = lib.books.len();
                let wide = lib.books[0].progress.is_some();
                let skip = usize::from(wide);
                let content = if wide { 232. } else { 0. }
                    + (count - skip).div_ceil(cols) as f32 * 338.;
                let most = (content - view.height()).max(0.);
                let spot = |index: usize| -> Rect {
                    if wide && index == 0 {
                        Rect::from_min_size(pos2(0., 0.), vec2(room, 232.))
                    } else {
                        let n = index - skip;
                        Rect::from_min_size(
                            pos2(
                                (n % cols) as f32 * cell,
                                if wide { 232. } else { 0. } + (n / cols) as f32 * 338.,
                            ),
                            vec2(cell, 338.),
                        )
                    }
                };
                let now = Instant::now();
                if active && !menu {
                    let current = lib
                        .books
                        .iter()
                        .position(|b| Some(b.id) == self.selected);
                    let mut index = current.unwrap_or(0);
                    let mut moved = false;
                    ctx.input(|i| {
                        for event in &i.events {
                            match event {
                                Event::Key {
                                    key,
                                    pressed: true,
                                    repeat,
                                    modifiers,
                                    ..
                                } if !modifiers.any() && self.naming.is_none() => {
                                    let row = |n: usize| {
                                        if wide && n == 0 { 0 } else { (n - skip) / cols + skip }
                                    };
                                    match key {
                                        Key::ArrowRight => index = (index + 1).min(count - 1),
                                        Key::ArrowLeft => index = index.saturating_sub(1),
                                        Key::ArrowDown => {
                                            index = if wide && index == 0 {
                                                1.min(count - 1)
                                            } else {
                                                (index + cols).min(count - 1)
                                            }
                                        }
                                        Key::ArrowUp => {
                                            index = if row(index) <= skip {
                                                0
                                            } else {
                                                index - cols
                                            }
                                        }
                                        Key::End => index = count - 1,
                                        Key::Home => index = 0,
                                        Key::Enter => {
                                            if !*repeat && (current.is_some() || wide) {
                                                open = Some(lib.books[index].id);
                                            }
                                            continue;
                                        }
                                        Key::Delete if current.is_some() => {
                                            self.dialog = Dialog::Delete(
                                                lib.books[index].id,
                                                lib.books[index].title.clone(),
                                            );
                                            continue;
                                        }
                                        Key::F2 if current.is_some() => {
                                            self.naming = Some((
                                                lib.books[index].id,
                                                lib.books[index].title.clone(),
                                                Instant::now(),
                                                false,
                                            ));
                                            self.fade.clear();
                                            self.scroll = true;
                                            continue;
                                        }
                                        _ => continue,
                                    }
                                    moved = true;
                                }
                                Event::MouseWheel { unit, delta, .. }
                                    if hover.is_some_and(|p| view.contains(p)) && delta.y != 0. =>
                                {
                                    let turn = match unit {
                                        MouseWheelUnit::Line => delta.y * 120.,
                                        MouseWheelUnit::Point => delta.y,
                                        MouseWheelUnit::Page => delta.y * view.height(),
                                    };
                                    if !self.shelf.4 {
                                        let at = self.shelf.0;
                                        self.shelf = (at, at, at, at, true);
                                        self.shelf_at = now;
                                    }
                                    let fine = turn.abs() < 120. || *unit == MouseWheelUnit::Point;
                                    self.shelf_pull = if fine { 70. } else { 14. };
                                    self.shelf.1 = (self.shelf.1
                                        - turn * if fine { 1. } else { 1.2 })
                                    .clamp(0., most);
                                    self.shelf.4 = true;
                                    self.lifts.clear();
                                }
                                _ => {}
                            }
                        }
                    });
                    if moved {
                        self.selected = Some(lib.books[index].id);
                        self.scroll = true;
                    }
                }
                if self.scroll {
                    self.scroll = false;
                    if let Some(i) = lib.books.iter().position(|b| Some(b.id) == self.selected) {
                        let area = spot(i);
                        let goal = if area.top() < self.shelf.0 {
                            area.top()
                        } else if area.bottom() > self.shelf.0 + view.height() {
                            area.bottom() - view.height()
                        } else {
                            self.shelf.0
                        };
                        if goal != self.shelf.0 {
                            if !self.shelf.4 {
                                self.shelf = (self.shelf.0, goal, self.shelf.0, self.shelf.0, true);
                                self.shelf_at = now;
                            }
                            self.shelf.1 = goal.clamp(0., most);
                            self.shelf_pull = 14.;
                        }
                    }
                }
                let thumb_track = Rect::from_min_max(
                    pos2(view.right() - 12., view.top() + 3.),
                    pos2(view.right() - 6., view.bottom() - 3.),
                );
                let handle = (thumb_track.height() * view.height() / content.max(1.))
                    .clamp(44., thumb_track.height().max(44.));
                if most > 0. {
                    let rail = ui.interact(
                        Rect::from_min_max(
                            pos2(view.right() - 12., view.top()),
                            view.max,
                        ),
                        Id::new(("shelf-bar", self.epoch)),
                        Sense::click_and_drag(),
                    );
                    let top = thumb_track.top()
                        + (thumb_track.height() - handle) * self.shelf.0 / most;
                    if rail.drag_started()
                        && let Some(p) = rail.interact_pointer_pos()
                    {
                        self.shelf_grip = Some(if (top..top + handle).contains(&p.y) {
                            p.y - top
                        } else {
                            handle / 2.
                        });
                    }
                    if let (Some(grip), Some(p)) = (self.shelf_grip, rail.interact_pointer_pos())
                        && rail.dragged()
                    {
                        let place = ((p.y - grip - thumb_track.top())
                            / (thumb_track.height() - handle).max(1.)
                            * most)
                            .clamp(0., most);
                        self.shelf = (place, place, place, place, false);
                    }
                    if rail.drag_stopped() {
                        self.shelf_grip = None;
                    }
                    if rail.clicked()
                        && let Some(p) = rail.interact_pointer_pos()
                    {
                        let goal = if p.y < top {
                            self.shelf.0 - view.height()
                        } else {
                            self.shelf.0 + view.height()
                        }
                        .clamp(0., most);
                        if !self.shelf.4 {
                            self.shelf = (self.shelf.0, goal, self.shelf.0, self.shelf.0, true);
                            self.shelf_at = now;
                        }
                        self.shelf.1 = goal;
                        self.shelf_pull = 14.;
                    }
                }
                if self.shelf.4 {
                    let span = now
                        .duration_since(self.shelf_at)
                        .as_secs_f32()
                        .clamp(0.001, 0.04);
                    self.shelf_at = now;
                    let ease = 1. - (-self.shelf_pull * span).exp();
                    let (place, goal, lead, trail, _) = self.shelf;
                    let lead = lead + (goal - lead) * ease;
                    let trail = trail + (lead - trail) * ease;
                    let stride = (trail - place) * ease;
                    let least = (24. * span).min((goal - place).abs());
                    let place = place
                        + if stride.abs() < least {
                            least.copysign(goal - place)
                        } else {
                            stride
                        };
                    self.shelf = (place, goal, lead, trail, true);
                    if (goal - place).abs() < 0.01
                        && (lead - goal).abs().max((trail - goal).abs()) < 4.
                    {
                        self.shelf = (goal, goal, goal, goal, false);
                    }
                    ctx.request_repaint();
                }
                self.shelf.0 = self.shelf.0.clamp(0., most);
                self.shelf.1 = self.shelf.1.clamp(0., most);
                let ratio = ctx.pixels_per_point();
                let scrolled = self.shelf.0;
                if scrolled.round() > 0. {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            pos2(screen.left(), view.top() - 1.),
                            vec2(screen.width(), 1.),
                        ),
                        0,
                        Color32::from_rgb(205, 190, 164),
                    );
                }
                let pointer = hover
                    .filter(|p| active && !menu && view.contains(*p) && edge_zone.is_none());
                let again = ctx.input(|i| {
                    i.pointer.button_double_clicked(PointerButton::Primary)
                        || i.pointer.button_triple_clicked(PointerButton::Primary)
                }) && self
                    .earlier
                    .zip(origin)
                    .is_some_and(|(a, b)| a.distance(b) < 6.);
                let held = ctx.input(|i| i.pointer.primary_down());
                let mut highlighted = None;
                let mut finish = None;
                let mut visible = vec![];
                ui.set_opacity(1.);
                let painter = ui.painter().with_clip_rect(view);
                for (index, book) in lib.books.iter().enumerate() {
                    let item = spot(index).translate(view.min.to_vec2() - vec2(0., scrolled));
                    let layer = ui.layer_id();
                    let editing = self.naming.as_ref().filter(|n| n.0 == book.id);
                    let label = item.top() + if wide && index == 0 { 84. } else { 255. };
                    if !self.shelf.4
                        && (label + 30. < view.top() || label > view.bottom())
                        && let Some((_, text, ..)) = editing
                    {
                        let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        finish = Some(
                            (!name.is_empty() && name != book.title)
                                .then(|| (book.id, name, item.intersect(view))),
                        );
                    }
                    if item.bottom() < view.top() - 8. || item.top() > view.bottom() + 8. {
                        continue;
                    }
                    let clickable = active && !menu && editing.is_none() && edge_zone.is_none();
                    visible.push(book.id);
                    let large = wide && index == 0;
                    let panel = Rect::from_min_size(
                        item.min + vec2(24., 12.),
                        vec2((item.width() - 50.).min(1100.), 200.),
                    );
                    let zone = if large {
                        panel
                    } else {
                        Rect::from_min_size(item.min + vec2(24., 16.), vec2(162., 290.))
                    };
                    let dots = if large {
                        Rect::from_min_size(
                            pos2(panel.right() - 46., item.top() + 22.),
                            vec2(34., 28.),
                        )
                    } else {
                        Rect::from_min_size(item.min + vec2(152., 256.), vec2(34., 28.))
                    };
                    let hovered = pointer.is_some_and(|p| zone.contains(p)) && !self.shelf.4;
                    let pointed = hovered && pointer.is_some_and(|p| dots.contains(p));
                    if hovered {
                        highlighted = Some(book.id);
                    }
                    let response = ui.interact(
                        zone.intersect(view),
                        Id::new(("book", book.id, self.epoch)),
                        Sense::click(),
                    );
                    let response = if hovered {
                        response.on_hover_cursor(CursorIcon::PointingHand)
                    } else {
                        response
                    };
                    let toggle = tap(dots) && clickable;
                    if toggle && let Some(p) = released {
                        ctx.data_mut(|d| d.insert_temp(response.id.with("at"), p));
                    }
                    let at = ctx
                        .data(|d| d.get_temp::<Pos2>(response.id.with("at")))
                        .unwrap_or(dots.center());
                    for popup in [
                        Popup::context_menu(&response).gap(0.).align(RectAlign::BOTTOM_START),
                        Popup::menu(&response)
                            .id(response.id.with("dots"))
                            .open_memory(toggle.then_some(SetOpenCommand::Toggle))
                            .anchor(PopupAnchor::Position(at))
                            .align(RectAlign::BOTTOM_START)
                            .gap(0.),
                    ] {
                        let opened = popup
                            .frame(
                                Frame::NONE
                                    .fill(Color32::from_rgb(240, 230, 212))
                                    .stroke(Stroke::new(1f32, Color32::from_rgb(203, 187, 160)))
                                    .corner_radius(10)
                                    .inner_margin(5)
                                    .shadow(epaint::Shadow {
                                        offset: [0, 5],
                                        blur: 20,
                                        spread: 0,
                                        color: Color32::from_black_alpha(70),
                                    }),
                            )
                            .show(|ui| {
                                let v = ui.visuals_mut();
                                v.widgets.hovered.weak_bg_fill = brown;
                                v.widgets.hovered.fg_stroke.color = CREAM;
                                v.widgets.hovered.bg_stroke = Stroke::NONE;
                                v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                                v.widgets.inactive.fg_stroke.color = umber;
                                v.widgets.hovered.corner_radius = 6.into();
                                v.override_text_color = None;
                                ui.spacing_mut().button_padding = vec2(12., 7.);
                                ui.set_min_width(170.);
                                for (label, action) in [
                                    ("Open", 0),
                                    ("Rename", 1),
                                    ("", 3),
                                    ("Delete from Library…", 2),
                                ] {
                                    if action == 3 {
                                        ui.add(Separator::default().spacing(10.));
                                        continue;
                                    }
                                    if ui
                                        .add(
                                            Button::new(RichText::new(label).size(13.))
                                                .min_size(vec2(170., 0.)),
                                        )
                                        .clicked()
                                    {
                                        match action {
                                            0 => open = Some(book.id),
                                            1 => {
                                                self.naming = Some((
                                                    book.id,
                                                    book.title.clone(),
                                                    Instant::now(),
                                                    false,
                                                ));
                                                self.fade.clear();
                                                self.scroll = true;
                                            }
                                            _ => {
                                                self.dialog =
                                                    Dialog::Delete(book.id, book.title.clone())
                                            }
                                        }
                                        ui.close();
                                    }
                                }
                            });
                        if opened.is_some() {
                            self.selected = Some(book.id);
                        }
                    }
                    if tap(zone)
                        && !tap(dots)
                        && clickable
                        && !again
                        && released.is_some_and(|p| view.contains(p))
                    {
                        open = Some(book.id);
                    }
                    let naming = self.naming.as_ref().is_some_and(|n| n.0 == book.id);
                    let lift = if naming {
                        0.
                    } else {
                        self.lifts.get(&book.id).copied().unwrap_or(0.)
                    };
                    let exact = (item.top() - lift) * ratio;
                    let moving = self.shelf.4 || lift != 0.;
                    let drawn = if moving { exact.floor() } else { exact.round() } / ratio;
                    let drift = if moving { exact / ratio - drawn } else { 0. };
                    let item = item.translate(vec2(0., drawn - item.top()));
                    let panel = panel.translate(vec2(0., drawn + 12. - panel.top()));
                    let first = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
                    let texture = self.covers.entry(book.id).or_insert_with(|| {
                        let scale = ratio.max(1.);
                        let [w, h] = [(156. * scale).round() as u32, (234. * scale).round() as u32];
                        let photo = lib
                            .db
                            .query_row("SELECT cover FROM books WHERE id=?", [book.id], |r| {
                                r.get::<_, Vec<u8>>(0)
                            })
                            .ok()
                            .and_then(|data| image::load_from_memory(&data).ok());
                        let (w, h) = photo.as_ref().map_or((w, h), |img| {
                            let f = (w as f32 / img.width() as f32).min(h as f32 / img.height() as f32);
                            (
                                (img.width() as f32 * f).round().max(1.) as u32,
                                (img.height() as f32 * f).round().max(1.) as u32,
                            )
                        });
                        let mut canvas = match &photo {
                            Some(img) => img
                                .resize_exact(w, h, image::imageops::FilterType::Triangle)
                                .to_rgba8(),
                            None => {
                                let hue = (book.id * 67).rem_euclid(360) as f32;
                                let hsl = |h: f32, s: f32, l: f32| -> [f32; 3] {
                                    let s = s / 255.;
                                    let l = l / 255.;
                                    let c = (1. - (2. * l - 1.).abs()) * s;
                                    let x = c * (1. - ((h / 60.) % 2. - 1.).abs());
                                    let m = l - c / 2.;
                                    let [r, g, b] = match (h / 60.) as u32 {
                                        0 => [c, x, 0.],
                                        1 => [x, c, 0.],
                                        2 => [0., c, x],
                                        3 => [0., x, c],
                                        4 => [x, 0., c],
                                        _ => [c, 0., x],
                                    };
                                    [(r + m) * 255., (g + m) * 255., (b + m) * 255.]
                                };
                                let from = hsl(hue, 80., 126.);
                                let to = hsl((hue + 24.) % 360., 92., 84.);
                                image::RgbaImage::from_fn(w, h, |x, y| {
                                    let fx = x as f32 / w as f32;
                                    let fy = y as f32 / h as f32;
                                    let len = (w * w + h * h) as f32;
                                    let t = ((fx * w as f32 * w as f32 + fy * h as f32 * h as f32)
                                        / len)
                                        .clamp(0., 1.);
                                    let c = [0, 1, 2].map(|i| (from[i] + (to[i] - from[i]) * t).round() as u8);
                                    image::Rgba([c[0], c[1], c[2], 255])
                                })
                            }
                        };
                        let fold = 13. * scale;
                        let radius = 6. * scale;
                        for (x, y, px) in canvas.enumerate_pixels_mut() {
                            let fx = x as f32 + 0.5;
                            let fy = y as f32 + 0.5;
                            let t = fx / fold;
                            if t < 1. {
                                let stops = [
                                    (0f32, [0f32, 0., 0., 46.]),
                                    (0.2, [255., 255., 255., 58.]),
                                    (0.5, [0., 0., 0., 30.]),
                                    (1., [0., 0., 0., 0.]),
                                ];
                                let k = stops.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(2);
                                let (a, b) = (stops[k], stops[k + 1]);
                                let f = (t - a.0) / (b.0 - a.0);
                                let shade: Vec<f32> =
                                    (0..4).map(|i| a.1[i] + (b.1[i] - a.1[i]) * f).collect();
                                let alpha = shade[3] / 255.;
                                for i in 0..3 {
                                    px[i] = (px[i] as f32 * (1. - alpha) + shade[i] * alpha).round() as u8;
                                }
                            }
                            let dx = (radius - fx).max(fx - (w as f32 - radius)).max(0.);
                            let dy = (radius - fy).max(fy - (h as f32 - radius)).max(0.);
                            let outside = (dx * dx + dy * dy).sqrt() - radius;
                            let edge = (-outside).min(fx).min(fy).min(w as f32 - fx).min(h as f32 - fy);
                            if edge < 1. {
                                for i in 0..3 {
                                    px[i] = (px[i] as f32 * (1. - 44. / 255.)).round() as u8;
                                }
                            }
                            px[3] = ((0.5 - outside).clamp(0., 1.) * 255.).round() as u8;
                        }
                        Some((
                            ctx.load_texture(
                                format!("cover{}", book.id),
                                ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    &canvas,
                                ),
                                TextureOptions::LINEAR,
                            ),
                            photo.is_some(),
                        ))
                    });
                    let biggest = if large { vec2(112., 168.) } else { vec2(156., 234.) };
                    let size = texture.as_ref().map_or(biggest, |(t, _)| {
                        let [w, h] = t.size().map(|n| n as f32);
                        let f = (biggest.x / w).min(biggest.y / h);
                        vec2(w * f, h * f)
                    });
                    let cover = if large {
                        Rect::from_min_size(
                            pos2(item.left() + 40., item.top() + 112. - size.y / 2.),
                            size,
                        )
                    } else {
                        Rect::from_min_size(
                            pos2(item.left() + 24., item.top() + 250. - size.y),
                            size,
                        )
                    };
                    let entrance = Entrance::new(self.launch, index);
                    let mut p = painter.clone();
                    if large {
                        for spread in (1..=14).rev() {
                            let s = spread as f32;
                            p.rect_filled(
                                Rect::from_min_max(
                                    panel.min + vec2(-s, 5. - s),
                                    panel.max + vec2(s, s * 1.3 - 1.),
                                ),
                                16. + s,
                                Color32::from_black_alpha(if spread > 7 && !hovered { 2 } else { 3 }),
                            );
                        }
                        p.rect_filled(
                            panel,
                            16,
                            if hovered {
                                Color32::from_rgb(244, 235, 219)
                            } else {
                                Color32::from_rgb(240, 230, 212)
                            },
                        );
                    }
                    let inside = if large { p.with_clip_rect(panel.intersect(view)) } else { p.clone() };
                    for (spread, weight) in (1..=16)
                        .rev()
                        .zip([1u8, 1, 1, 1, 1, 1, 2, 2, 2, 3, 3, 4, 4, 5, 5, 6])
                    {
                        let s = spread as f32;
                        inside.rect_filled(
                            Rect::from_min_max(
                                cover.min + vec2(-s, 6. - s),
                                cover.max + vec2(s, s * 1.4 - 1.),
                            ),
                            6. + s,
                            Color32::from_black_alpha(weight + u8::from(hovered && !large)),
                        );
                    }
                    if let Some((t, photo)) = texture {
                        p.image(
                            t.id(),
                            cover,
                            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                        if !*photo {
                            let k = size.x / 156.;
                            let mut job = LayoutJob::default();
                            let words = FontId::new(17. * k, FontFamily::Name("Strong".into()));
                            let widest = book
                                .title
                                .split_whitespace()
                                .map(|w| {
                                    ctx.fonts(|f| {
                                        f.layout_no_wrap(w.into(), words.clone(), Color32::WHITE)
                                            .size()
                                            .x
                                    })
                                })
                                .fold(126. * k, f32::max);
                            job.append(
                                &book.title,
                                0.,
                                TextFormat {
                                    font_id: FontId::new(
                                        (17. * 126. * k / widest).floor().max(14. * k) * 1.,
                                        FontFamily::Name("Strong".into()),
                                    ),
                                    color: Color32::from_rgba_unmultiplied(255, 255, 255, 245),
                                    ..Default::default()
                                },
                            );
                            job.wrap = text::TextWrapping {
                                max_width: 126. * k,
                                max_rows: (145. / 24.) as usize,
                                break_anywhere: false,
                                overflow_character: Some('…'),
                            };
                            p.galley(cover.min + vec2(18., 30.) * k, p.layout_job(job), Color32::WHITE);
                            let mut job = LayoutJob::simple(
                                book.author.clone(),
                                FontId::new(11. * k, FontFamily::Name("Medium".into())),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 205),
                                126. * k,
                            );
                            job.wrap.max_rows = 2;
                            let galley = p.layout_job(job);
                            p.galley(
                                cover.min + vec2(18. * k, 220. * k - galley.size().y),
                                galley,
                                Color32::WHITE,
                            );
                        }
                    }
                    if hovered && !large {
                        p.rect_filled(cover, 6, Color32::from_black_alpha(18));
                    }
                    if Some(book.id) == self.selected {
                        p.rect_stroke(
                            if large { panel.expand(5.) } else { cover.expand(5.) },
                            if large { 21 } else { 10 },
                            Stroke::new(3f32, Color32::from_rgba_unmultiplied(138, 90, 59, 190)),
                            StrokeKind::Middle,
                        );
                    }
                    if entrance.cover < 1. {
                        p.rect_filled(item, 0, WARM.gamma_multiply(1. - entrance.cover));
                    }
                    p.set_opacity(entrance.label);
                    let place = match book.progress {
                        None => "New".to_owned(),
                        Some(v) => format!("{}%", (v * 100.).round()),
                    };
                    let semibold = |size: f32| FontId::new(size, FontFamily::Name("SemiBold".into()));
                    let bold = FontId::new(22., FontFamily::Name("Strong".into()));
                    if large {
                        let start = item.left() + 180.;
                        let button = Rect::from_min_size(
                            pos2(panel.right() - 190., item.top() + 95.),
                            vec2(164., 34.),
                        );
                        let span = if panel.width() > 640. {
                            button.left() - 28.
                        } else {
                            panel.right() - 52.
                        } - start;
                        let mut job = LayoutJob::simple(
                            book.title.clone(),
                            bold.clone(),
                            umber,
                            span.max(20.),
                        );
                        job.wrap.max_rows = 2;
                        job.wrap.break_anywhere = false;
                        let title = p.layout_job(job);
                        let two = title.rows.len() > 1;
                        let mut line = item.top() + 134.
                            - (93. + if two { 28. } else { 0. }
                                - if book.author.is_empty() { 24. } else { 0. })
                                / 2.;
                        p.text(
                            pos2(start, line - 13.),
                            Align2::LEFT_CENTER,
                            "Last Read",
                            semibold(12.),
                            brown,
                        );
                        for (n, row) in title.rows.iter().enumerate().filter(|_| !naming) {
                            p.text(
                                pos2(start, line + 14. + 28. * n as f32),
                                Align2::LEFT_CENTER,
                                row.text(),
                                bold.clone(),
                                umber,
                            );
                        }
                        line += if two { 58. } else { 30. };
                        let mut job = LayoutJob::simple_singleline(
                            book.author.clone(),
                            FontId::proportional(13.),
                            dust,
                        );
                        job.wrap = text::TextWrapping::truncate_at_width(span.max(20.));
                        let author = p.layout_job(job);
                        p.galley(pos2(start, line + 10. - author.size().y / 2.), author, dust);
                        line += if book.author.is_empty() { 12. } else { 36. };
                        let length = (span - 48.).clamp(10., 360.);
                        p.text(
                            pos2(start + length + 12., line + 2.),
                            Align2::LEFT_CENTER,
                            &place,
                            FontId::new(12., FontFamily::Name("Medium".into())),
                            dust,
                        );
                        p.rect_filled(
                            Rect::from_min_size(pos2(start, line), vec2(length, 5.)),
                            2.5,
                            Color32::from_rgb(213, 199, 174),
                        );
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(start, line),
                                vec2(
                                    (length * book.progress.unwrap_or(0.) as f32).max(5.),
                                    5.,
                                ),
                            ),
                            2.5,
                            brown,
                        );
                        if panel.width() > 640. {
                            p.rect_filled(
                                button,
                                17,
                                if hovered && !pointed {
                                    Color32::from_rgb(153, 103, 72)
                                } else {
                                    brown
                                },
                            );
                            p.text(
                                button.center(),
                                Align2::CENTER_CENTER,
                                if place == "100%" { "Open" } else { "Continue Reading" },
                                semibold(14.),
                                CREAM,
                            );
                        }
                        if pointed {
                            p.rect_filled(
                                Rect::from_min_size(
                                    pos2(panel.right() - 42.5, item.top() + 25.),
                                    vec2(27., 22.),
                                ),
                                11,
                                Color32::from_rgb(217, 203, 178),
                            );
                        }
                        for step in 0..3 {
                            p.circle_filled(
                                pos2(panel.right() - 34.5 + step as f32 * 5.5, item.top() + 36.),
                                1.6,
                                if pointed { umber } else { dust },
                            );
                        }
                    } else if !naming {
                        let mut job =
                            LayoutJob::simple(book.title.clone(), semibold(13.), umber, 126.);
                        job.wrap.max_rows = 1;
                        job.wrap.overflow_character = None;
                        let first = p.layout_job(job);
                        let taken = first.rows.first().map_or(0, |r| r.char_count_including_newline());
                        let rest: String = book.title.chars().skip(taken).collect::<String>().trim().to_owned();
                        p.galley(
                            pos2(item.left() + 24., item.top() + 270. - first.size().y / 2.),
                            first,
                            umber,
                        );
                        if !rest.is_empty() {
                            let mut job = LayoutJob::simple_singleline(rest.clone(), semibold(13.), umber);
                            job.wrap = text::TextWrapping::truncate_at_width(156.);
                            let second = p.layout_job(job);
                            p.galley(
                                pos2(item.left() + 24., item.top() + 287. - second.size().y / 2.),
                                second,
                                umber,
                            );
                        }
                        let meta = if book.author.is_empty() {
                            place.clone()
                        } else {
                            format!("{place}  ·  {}", book.author)
                        };
                        let mut job =
                            LayoutJob::simple_singleline(meta, FontId::proportional(12.), dust);
                        job.wrap = text::TextWrapping::truncate_at_width(156.);
                        let meta = p.layout_job(job);
                        p.galley(
                            pos2(
                                item.left() + 24.,
                                item.top() + if rest.is_empty() { 288. } else { 305. }
                                    - meta.size().y / 2.,
                            ),
                            meta,
                            dust,
                        );
                        if pointed {
                            p.rect_filled(
                                Rect::from_min_size(item.min + vec2(156., 259.), vec2(27., 22.)),
                                11,
                                Color32::from_rgb(208, 192, 164),
                            );
                        }
                        for step in 0..3 {
                            p.circle_filled(
                                item.min + vec2(164. + step as f32 * 5.5, 270.),
                                1.6,
                                if pointed { umber } else { dust },
                            );
                        }
                    }
                    if let Some((_, text, since, menu)) = self.naming.as_mut().filter(|n| n.0 == book.id) {
                        let field = if large {
                            Rect::from_min_size(
                                item.min
                                    + vec2(172., if book.author.is_empty() { 96. } else { 84. }),
                                vec2((item.width() - 250.).min(440.), 34.),
                            )
                        } else {
                            Rect::from_min_size(item.min + vec2(15., 255.), vec2(174., 30.))
                        };
                        let t = (since.elapsed().as_secs_f32() / 0.12).min(1.);
                        let mut child = ui.new_child(
                            UiBuilder::new()
                                .max_rect(field)
                                .id_salt(("naming", book.id))
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        child.set_clip_rect(view);
                        if animate && t < 1. {
                            child.set_opacity(0.2 + 0.8 * (1. - (1. - t).powi(3)));
                            ctx.request_repaint();
                        }
                        let ink = Color32::from_rgb(58, 47, 37);
                        child.painter().rect(
                            field,
                            8,
                            Color32::from_rgb(251, 244, 232),
                            Stroke::new(3f32, Color32::from_rgb(188, 144, 105)),
                            StrokeKind::Inside,
                        );
                        let v = child.visuals_mut();
                        v.selection.bg_fill = Color32::from_rgb(221, 190, 156);
                        v.selection.stroke = Stroke::new(1f32, ink);
                        v.text_cursor.stroke = Stroke::new(1f32, ink);
                        v.text_cursor.on_duration = 0.53;
                        v.text_cursor.off_duration = 0.53;
                        v.override_text_color = Some(ink);
                        let id = Id::new(("rename", book.id, *since));
                        let earlier = TextEdit::load_state(ctx, id);
                        let fresh = earlier.is_none();
                        let output = TextEdit::singleline(text)
                            .id(id)
                            .font(FontId::new(
                                if large { 17. } else { 13. },
                                FontFamily::Name("SemiBold".into()),
                            ))
                            .text_color(ink)
                            .frame(false)
                            .margin(Margin::symmetric(7, 0))
                            .desired_width(field.width())
                            .vertical_align(Align::Center)
                            .min_size(field.size())
                            .char_limit(512)
                            .show(&mut child);
                        let mut state = output.state.clone();
                        if fresh {
                            state.cursor.set_char_range(Some(text::CCursorRange::two(
                                text::CCursor::new(0),
                                text::CCursor::new(text.chars().count()),
                            )));
                            state.clone().store(ctx, id);
                            output.response.request_focus();
                        } else if ctx.input(|i| {
                            i.pointer.button_down(PointerButton::Secondary)
                                || i.pointer.button_released(PointerButton::Secondary)
                        }) {
                            state
                                .cursor
                                .set_char_range(earlier.and_then(|s| s.cursor.char_range()));
                            state.clone().store(ctx, id);
                        }
                        let range = state.cursor.char_range();
                        let chosen = range.map_or(0..0, |r| {
                            let [a, b] = r.sorted_cursors();
                            a.index..b.index
                        });
                        let picked: String = text
                            .chars()
                            .skip(chosen.start)
                            .take(chosen.len())
                            .collect();
                        let options = Popup::context_menu(&output.response)
                            .id(id.with("menu"))
                            .frame(
                                Frame::NONE
                                    .fill(Color32::from_rgb(240, 230, 212))
                                    .stroke(Stroke::new(1f32, Color32::from_rgb(203, 187, 160)))
                                    .corner_radius(10)
                                    .inner_margin(5)
                                    .shadow(epaint::Shadow {
                                        offset: [0, 5],
                                        blur: 20,
                                        spread: 0,
                                        color: Color32::from_black_alpha(70),
                                    }),
                            )
                            .show(|ui| {
                                let v = ui.visuals_mut();
                                v.widgets.hovered.weak_bg_fill = brown;
                                v.widgets.hovered.fg_stroke.color = CREAM;
                                v.widgets.hovered.bg_stroke = Stroke::NONE;
                                v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                                v.widgets.inactive.fg_stroke.color = umber;
                                v.widgets.hovered.corner_radius = 6.into();
                                v.override_text_color = None;
                                ui.spacing_mut().button_padding = vec2(12., 7.);
                                ui.set_min_width(170.);
                                let mut action = None;
                                for (n, label, enabled) in [
                                    (0, "Cut", !chosen.is_empty()),
                                    (1, "Copy", !chosen.is_empty()),
                                    (2, "Paste", true),
                                    (3, "", true),
                                    (4, "Select All", !text.is_empty()),
                                ] {
                                    if n == 3 {
                                        ui.add(Separator::default().spacing(10.));
                                    } else if ui
                                        .add_enabled(
                                            enabled,
                                            Button::new(RichText::new(label).size(13.))
                                                .min_size(vec2(170., 0.)),
                                        )
                                        .clicked()
                                    {
                                        action = Some(n);
                                        ui.close();
                                    }
                                }
                                action
                            });
                        let open_menu = options.is_some();
                        match options.and_then(|o| o.inner) {
                            Some(0) => {
                                ctx.copy_text(picked.clone());
                                *text = text
                                    .chars()
                                    .take(chosen.start)
                                    .chain(text.chars().skip(chosen.end))
                                    .collect();
                                state.cursor.set_char_range(Some(text::CCursorRange::one(
                                    text::CCursor::new(chosen.start),
                                )));
                                state.clone().store(ctx, id);
                            }
                            Some(1) => ctx.copy_text(picked.clone()),
                            Some(2) => {
                                output.response.request_focus();
                                ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                            }
                            Some(4) => {
                                state.cursor.set_char_range(Some(text::CCursorRange::two(
                                    text::CCursor::new(0),
                                    text::CCursor::new(text.chars().count()),
                                )));
                                state.clone().store(ctx, id);
                            }
                            _ => {}
                        }
                        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
                        if open_menu || *menu {
                            if !open_menu {
                                output.response.request_focus();
                            }
                            *menu = open_menu;
                        } else if escape {
                            finish = Some(None);
                        } else if output.response.lost_focus()
                            || !fresh && !output.response.has_focus() && !ctx.memory(|m| m.has_focus(id))
                        {
                            let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
                            finish = Some(
                                (!name.is_empty() && name != book.title)
                                    .then(|| (book.id, name, item.intersect(view))),
                            );
                        }
                    }
                    let last = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
                    if drift != 0. || entrance.offset != 0. {
                        drifts.push((layer, first, last, vec2(entrance.offset, drift)));
                    }
                }
                if let Some(done) = finish.take() {
                    self.naming = None;
                    rename = done;
                }
                let span = self
                    .lift_at
                    .map_or(0.006, |t| now.duration_since(t).as_secs_f32().min(0.04));
                if let Some(book) = highlighted {
                    self.lifts.entry(book).or_insert(0.);
                }
                let ease = 1. - (-30. * span).exp();
                let mut lifting = false;
                self.lifts.retain(|book, lift| {
                    let goal = if Some(*book) == highlighted {
                        if held { -1.5 } else { 3. }
                    } else {
                        0.
                    };
                    if self.shelf.4 || !animate {
                        false
                    } else if (goal - *lift).abs() > 0.02 {
                        *lift += (goal - *lift) * ease;
                        lifting = true;
                        true
                    } else if goal != 0. {
                        *lift = goal;
                        true
                    } else {
                        false
                    }
                });
                if lifting {
                    self.lift_at = Some(now);
                    ctx.request_repaint();
                } else {
                    self.lift_at = None;
                }
                if most > 0. {
                    let top = thumb_track.top()
                        + (thumb_track.height() - handle) * self.shelf.0 / most;
                    let over = hover.is_some_and(|p| {
                        Rect::from_min_size(pos2(thumb_track.left(), top), vec2(6., handle))
                            .contains(p)
                    }) || self.shelf_grip.is_some();
                    ui.painter().rect_filled(
                        Rect::from_min_size(pos2(thumb_track.left(), top), vec2(6., handle)),
                        3,
                        Color32::from_rgba_unmultiplied(58, 47, 37, if over { 150 } else { 90 }),
                    );
                }
                self.covers.retain(|k, _| visible.contains(k));
            });

        if let Some((_, requested)) = &mut self.checking {
            *requested |= manual;
        } else if (manual || self.updates.is_none()) && self.installing.is_none() && !closing {
            let (tx, rx) = mpsc::channel();
            let home = self.home.clone();
            let wake = ctx.clone();
            self.checking = Some((rx, manual));
            self.update_notice = None;
            let _ = std::thread::Builder::new().spawn(move || {
                let check = UpdateCheck::check(&home, || {
                    use ureq::Error;
                    if cfg!(any(test, all(unix, feature = "isolated"))) {
                        return Err("No internet");
                    }
                    let url = "https://api.github.com/repos/AidarSource/hoverlibrary-ebook-reader/releases/latest";
                    CLIENT.get(url)
                        .header("Accept", "application/vnd.github+json")
                        .header("User-Agent", "HoverLibrary")
                        .call()
                        .and_then(|mut res| {
                            res.body_mut().with_config().limit(1024 * 1024).read_to_string()
                        })
                        .map_err(|e| match e {
                            Error::HostNotFound
                            | Error::ConnectionFailed
                            | Error::Io(_)
                            | Error::Timeout(_) => "No internet",
                            _ => "Couldn’t check",
                        })
                });
                let _ = tx.send(check);
                wake.request_repaint();
            });
            ctx.request_repaint();
        }

        match caption {
            Some(0) => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Some(1) if full => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)),
            Some(1) => ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized)),
            Some(_) => ctx.send_viewport_cmd(ViewportCommand::Close),
            None => {}
        }
        if moving {
            ctx.request_repaint();
        }
        let choose_text = "Select an empty folder to save your imported books.\nIf you’ve used HoverLibrary before,\nyou can also open your existing library.";
        let change_text =
            "Copy your books and progress to an empty folder\nor open an existing library.";
        let delete_text = "This permanently deletes the library copy and your reading progress. The original file outside the library will not be deleted.";
        let leave_text = "Cancel to reconnect the library and try again. Leaving now loses the latest reading position.";
        let alert: Option<(String, String, Option<&str>, &str, bool)> = match &self.dialog {
            Dialog::Leave(_) => Some((
                "Couldn’t save your place".into(),
                if self.error.is_empty() {
                    leave_text.into()
                } else {
                    format!("{leave_text}\n\n{}", self.error)
                },
                None,
                "Leave",
                true,
            )),
            _ if !self.error.is_empty() => {
                let (question, details) = self.error.split_once('\n').unwrap_or((&self.error, ""));
                Some((
                    question.trim_end_matches('.').to_owned(),
                    details.trim().to_owned(),
                    None,
                    "OK",
                    false,
                ))
            }
            Dialog::Folder => Some((
                if self.lib.is_some() {
                    "Change library folder"
                } else {
                    "Choose a library folder"
                }
                .into(),
                if self.lib.is_some() {
                    change_text
                } else {
                    choose_text
                }
                .into(),
                Some(if self.lib.is_some() { "Cancel" } else { "Quit" }),
                "Select Folder",
                false,
            )),
            Dialog::Delete(_, name) => {
                let mut short: String = name.chars().take(200).collect();
                if short.len() < name.len() {
                    short.push('…');
                }
                Some((
                    format!("Delete “{short}”?"),
                    delete_text.into(),
                    None,
                    "Delete",
                    true,
                ))
            }
            Dialog::None => None,
        };
        if let Some((question, details, cancel_text, agree, danger)) = alert {
            let folder_card = matches!(self.dialog, Dialog::Folder) && self.error.is_empty();
            let monitor = ctx
                .input(|i| i.viewport().monitor_size)
                .unwrap_or(screen.size());
            let compact = monitor.x < 740.
                || monitor.y < 620.
                || screen.width() < 740.
                || screen.height() < 620.;
            let width = if folder_card {
                660f32.min(monitor.x - 80.).min(screen.width() - 40.)
            } else {
                340f32.min(screen.width() - 40.)
            };
            let margin = if folder_card {
                if compact { 24. } else { 48. }
            } else {
                0.
            };
            let spacing = if folder_card {
                if compact { 10. } else { 16. }
            } else {
                8.
            };
            let umber = Color32::from_rgb(58, 47, 37);
            let id = Id::new(
                if self.error.is_empty() || matches!(self.dialog, Dialog::Leave(_)) {
                    "confirm"
                } else {
                    "error"
                },
            );
            let enter = !active && ctx.input(|i| i.key_pressed(Key::Enter));
            let mut accepted = false;
            let mut rejected = !active && esc;
            let settled = self
                .shown
                .get(&LayerId::new(Order::Foreground, id))
                .is_some_and(|s| s.1.elapsed() > Duration::from_millis(500));
            Modal::new(id)
                .backdrop_color(Color32::TRANSPARENT)
                .frame(Frame::NONE)
                .area(Modal::default_area(id).anchor(Align2::CENTER_CENTER, vec2(0., -12.)))
                .show(ctx, |ui| {
                    ui.set_clip_rect(screen);
                    let shade = ui.painter().add(Shape::Noop);
                    let card = Frame::NONE
                        .fill(if folder_card {
                            Color32::from_rgb(244, 234, 219)
                        } else {
                            Color32::from_rgb(240, 230, 212)
                        })
                        .corner_radius(if folder_card { 24 } else { 16 })
                        .inner_margin(if folder_card {
                            Margin::same(margin as i8)
                        } else {
                            Margin {
                                left: 22,
                                right: 22,
                                top: 24,
                                bottom: 20,
                            }
                        })
                        .show(ui, |ui| {
                            let inner = if folder_card {
                                width - 2. * margin
                            } else {
                                width - 44.
                            };
                            ui.set_width(inner);
                            ui.spacing_mut().item_spacing = vec2(0., spacing);
                            ui.vertical_centered(|ui| {
                                if folder_card {
                                    let k = if compact { 1. } else { 1.6 };
                                    let (area, _) = ui.allocate_exact_size(
                                        if compact {
                                            vec2(112., 90.)
                                        } else {
                                            vec2(179.2, 144.)
                                        },
                                        Sense::hover(),
                                    );
                                    let p = ui.painter();
                                    let at = |x: f32, y: f32| area.min + vec2(x, y) * k;
                                    let rounded =
                                        |x: f32,
                                         y: f32,
                                         w: f32,
                                         h: f32,
                                         r: f32,
                                         turn: f32,
                                         origin: Pos2| {
                                            let mut points = vec![];
                                            for (cx, cy, start) in [
                                                (x + w - r, y + r, -90f32),
                                                (x + w - r, y + h - r, 0.),
                                                (x + r, y + h - r, 90.),
                                                (x + r, y + r, 180.),
                                            ] {
                                                for step in 0..=8 {
                                                    let a =
                                                        (start + step as f32 * 11.25).to_radians();
                                                    let (px, py) =
                                                        (cx + r * a.cos(), cy + r * a.sin());
                                                    let t = turn.to_radians();
                                                    let (rx, ry) = (
                                                        px * t.cos() - py * t.sin(),
                                                        px * t.sin() + py * t.cos(),
                                                    );
                                                    points.push(
                                                        area.min
                                                            + (origin.to_vec2() + vec2(rx, ry)) * k,
                                                    );
                                                }
                                            }
                                            points
                                        };
                                    let flat = |c: u32| {
                                        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
                                    };
                                    p.add(Shape::ellipse_filled(
                                        at(56., 79.5),
                                        vec2(46., 4.5) * k,
                                        flat(0xDFCFB5),
                                    ));
                                    for (x, y, w, h) in [(11., 20., 37., 24.), (11., 27., 90., 52.)]
                                    {
                                        p.add(Shape::convex_polygon(
                                            rounded(x, y, w, h, 7., 0., Pos2::ZERO),
                                            flat(0xAC6B3F),
                                            Stroke::NONE,
                                        ));
                                    }
                                    for (x, y, angle, color) in [
                                        (20., 14., -9., 0x658274),
                                        (40., 4., -3., 0xAD5441),
                                        (60., 12., 4., 0x6A788D),
                                        (77., 8., 12., 0x796043),
                                    ] {
                                        p.add(Shape::convex_polygon(
                                            rounded(0., 0., 16., 52., 3., angle, pos2(x, y)),
                                            flat(color),
                                            Stroke::NONE,
                                        ));
                                        for top in [6., 9., 22.] {
                                            p.add(Shape::convex_polygon(
                                                rounded(3., top, 10., 1.3, 0.6, angle, pos2(x, y)),
                                                flat(0xF4D49C),
                                                Stroke::NONE,
                                            ));
                                        }
                                    }
                                    let outline = rounded(9., 34., 94., 45., 7., 0., Pos2::ZERO);
                                    let mut face = Mesh::default();
                                    let tint = |point: Pos2| {
                                        let t = (((point.y - area.min.y) / k - 34.) / 45.)
                                            .clamp(0., 1.);
                                        Color32::from_rgb(
                                            (235. + (203. - 235.) * t).round() as u8,
                                            (181. + (129. - 181.) * t).round() as u8,
                                            (118. + (73. - 118.) * t).round() as u8,
                                        )
                                    };
                                    let middle = at(56., 56.5);
                                    face.colored_vertex(middle, tint(middle));
                                    for point in &outline {
                                        face.colored_vertex(*point, tint(*point));
                                    }
                                    let n = outline.len() as u32;
                                    for i in 0..n {
                                        face.add_triangle(0, 1 + i, 1 + (i + 1) % n);
                                    }
                                    p.add(face);
                                    p.add(Shape::closed_line(
                                        outline,
                                        Stroke::new(k, flat(0xBE7742)),
                                    ));
                                    for side in [-1f32, 1.] {
                                        let mut page = vec![];
                                        for (start, control, end) in [
                                            (
                                                (56., 50.),
                                                (56. + side * 6., 46.),
                                                (56. + side * 13., 48.),
                                            ),
                                            (
                                                (56. + side * 13., 64.),
                                                (56. + side * 6., 62.),
                                                (56., 66.),
                                            ),
                                        ] {
                                            for step in 0..=12 {
                                                let t = step as f32 / 12.;
                                                let u = 1. - t;
                                                page.push(at(
                                                    u * u * start.0
                                                        + 2. * u * t * control.0
                                                        + t * t * end.0,
                                                    u * u * start.1
                                                        + 2. * u * t * control.1
                                                        + t * t * end.1,
                                                ));
                                            }
                                        }
                                        p.add(Shape::closed_line(
                                            page,
                                            Stroke::new(2.2 * k, flat(0xFFF1D4)),
                                        ));
                                    }
                                }
                                ui.add(Label::new(
                                    RichText::new(&question)
                                        .font(FontId::new(
                                            if folder_card { 32. } else { 16. },
                                            FontFamily::Name(
                                                if folder_card { "Strong" } else { "SemiBold" }
                                                    .into(),
                                            ),
                                        ))
                                        .color(umber),
                                ));
                                if !details.is_empty() {
                                    ScrollArea::vertical()
                                        .max_height(screen.height() / 2.)
                                        .show(ui, |ui| {
                                            ui.vertical_centered(|ui| {
                                                ui.add(Label::new(
                                                    RichText::new(&details)
                                                        .size(if folder_card { 18. } else { 13. })
                                                        .color(Color32::from_rgb(97, 84, 67)),
                                                ));
                                            });
                                        });
                                }
                                if folder_card && let Some(lib) = &self.lib {
                                    ui.add_space(6.);
                                    ui.add(Label::new(
                                        RichText::new("Current folder")
                                            .font(FontId::new(
                                                15.,
                                                FontFamily::Name("SemiBold".into()),
                                            ))
                                            .color(Color32::from_rgb(116, 90, 68)),
                                    ));
                                    let path = lib.folder.display().to_string();
                                    let room = inner - 28.;
                                    let font = FontId::proportional(16.);
                                    let measure = |text: &str| {
                                        ui.fonts(|f| {
                                            f.layout_no_wrap(text.into(), font.clone(), umber)
                                                .size()
                                                .x
                                        })
                                    };
                                    let chars: Vec<char> = path.chars().collect();
                                    let mut shown = path.clone();
                                    if measure(&path) > room {
                                        let mut keep = chars.len();
                                        while keep > 0 {
                                            keep -= 1;
                                            let head: String =
                                                chars[..keep.div_ceil(2)].iter().collect();
                                            let tail: String =
                                                chars[chars.len() - keep / 2..].iter().collect();
                                            shown = format!("{head}…{tail}");
                                            if measure(&shown) <= room {
                                                break;
                                            }
                                        }
                                    }
                                    Frame::NONE
                                        .fill(Color32::from_rgb(232, 220, 200))
                                        .corner_radius(12)
                                        .inner_margin(12)
                                        .show(ui, |ui| {
                                            ui.set_width(inner - 24.);
                                            ui.vertical_centered(|ui| {
                                                ui.add(Label::new(
                                                    RichText::new(shown)
                                                        .font(font.clone())
                                                        .color(Color32::from_rgb(93, 73, 55)),
                                                ));
                                            });
                                        })
                                        .response
                                        .on_hover_text(path);
                                }
                                ui.add_space(10. + spacing);
                                let tall = if folder_card { 50. } else { 34. };
                                let gap = if cancel_text.is_some() { 16. } else { 10. };
                                let mut buttons = vec![];
                                if danger || cancel_text.is_some() {
                                    buttons.push((cancel_text.unwrap_or("Cancel"), false));
                                }
                                buttons.push((agree, true));
                                let each = (inner - gap * (buttons.len() - 1) as f32)
                                    / buttons.len() as f32;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for (label, confirm) in buttons {
                                        let (rect, response) = ui
                                            .allocate_exact_size(vec2(each, tall), Sense::click());
                                        let fill = if !confirm {
                                            Color32::from_rgb(221, 207, 183)
                                        } else if danger {
                                            Color32::from_rgb(180, 67, 47)
                                        } else {
                                            Color32::from_rgb(138, 90, 59)
                                        };
                                        ui.painter().rect_filled(rect, tall / 2., fill);
                                        if response.has_focus()
                                            || !confirm
                                                && danger
                                                && ctx.memory(|m| m.focused().is_none())
                                        {
                                            ui.painter().rect_stroke(
                                                rect,
                                                tall / 2.,
                                                Stroke::new(3f32, Color32::from_rgb(188, 144, 105)),
                                                StrokeKind::Inside,
                                            );
                                        }
                                        ui.painter().text(
                                            rect.center(),
                                            Align2::CENTER_CENTER,
                                            label,
                                            FontId::new(
                                                if folder_card { 18. } else { 14. },
                                                FontFamily::Name("SemiBold".into()),
                                            ),
                                            if confirm {
                                                Color32::from_rgb(255, 248, 236)
                                            } else {
                                                umber
                                            },
                                        );
                                        if !active
                                            && (settled || !danger || !confirm)
                                            && (response.clicked() || tap(rect))
                                        {
                                            if confirm {
                                                accepted = true;
                                            } else {
                                                rejected = true;
                                            }
                                        }
                                    }
                                });
                            });
                        });
                    let rect = card.response.rect.translate(vec2(0., 10.));
                    let mut layers = vec![];
                    for spread in (-10..=34).rev() {
                        let alpha =
                            (3.5 * (-((spread * spread) as f32) / 300.).exp()).round() as u8;
                        if alpha > 0 {
                            layers.push(Shape::rect_filled(
                                rect.expand(spread as f32),
                                (16 + spread) as f32,
                                Color32::from_black_alpha(alpha),
                            ));
                        }
                    }
                    ui.painter().set(shade, Shape::Vec(layers));
                });
            if enter {
                if danger {
                    rejected = true;
                } else {
                    accepted = true;
                }
            }
            if accepted {
                match &self.dialog {
                    Dialog::Leave(close) => {
                        self.reader = None;
                        quit = *close;
                        dismiss = true;
                        self.error.clear();
                    }
                    _ if !self.error.is_empty() => self.error.clear(),
                    Dialog::Folder => {
                        let mut picker = rfd::FileDialog::new()
                            .set_parent(frame)
                            .set_title("Select Library Folder");
                        if let Some(lib) = &self.lib {
                            picker =
                                picker.set_directory(lib.folder.parent().unwrap_or(&lib.folder));
                        }
                        folder = picker.pick_folder();
                    }
                    Dialog::Delete(id, _) => delete = Some(*id),
                    Dialog::None => {}
                }
            } else if rejected {
                match &self.dialog {
                    Dialog::Leave(_) => {
                        dismiss = true;
                        self.error.clear();
                    }
                    _ if !self.error.is_empty() => self.error.clear(),
                    _ if self.lib.is_none() => quit = true,
                    _ => dismiss = true,
                }
            }
        }
        if let Some(path) = folder {
            if self.lib.as_ref().is_some_and(|l| l.folder == path) {
                dismiss = true;
            } else {
                match Library::open(&self.home, &path, self.lib.as_ref(), false) {
                    Ok(lib) => {
                        self.look = Appearance::new(&lib);
                        self.lib = Some(lib);
                        self.covers.clear();
                        self.selected = None;
                        self.lettered = false;
                        self.epoch += 1;
                        dismiss = true;
                    }
                    Err(e) => self.error = format!("Couldn’t change the folder\n{e:#}"),
                }
            }
        }
        if let Some(lib) = &mut self.lib {
            if old != self.look {
                if let Err(e) = self.look.apply(lib) {
                    self.error = format!("Couldn’t save to the library\n{e:#}");
                }
                if self.reader.is_some() && !first_page {
                    self.fade_time =
                        if old.zoom != self.look.zoom || old.margins != self.look.margins {
                            0.12
                        } else {
                            0.2
                        };
                    self.opening = false;
                    changed = true;
                }
                ctx.request_repaint();
            }
            if let Some(id) = open {
                match Reader::open(lib, id) {
                    Ok(reader) => {
                        self.reader = Some(reader);
                        self.revealed = false;
                        self.fade_time = 0.24;
                        self.opening = true;
                        changed = true;
                        self.selected = None;
                    }
                    Err(e) => self.error = format!("Couldn’t open this book\n{e:#}"),
                }
            }
            if back && let Some(reader) = &mut self.reader {
                match reader.save(lib) {
                    Ok(()) => {
                        self.textures = reader.images.values().cloned().collect();
                        self.reader = None;
                        self.epoch += 1;
                        self.fade_time = 0.2;
                        self.opening = true;
                        changed = true;
                    }
                    Err(e) => {
                        self.error = format!("{e:#}");
                        self.dialog = Dialog::Leave(false);
                    }
                }
            }
            if let Some((id, name, area)) = rename {
                match lib.update(id, Change::Rename(&name)) {
                    Ok(()) => {
                        self.fade_time = 0.15;
                        self.opening = false;
                        self.fade_area = Some(area);
                        changed = true;
                    }
                    Err(e) => self.error = format!("Couldn’t rename this book\n{e:#}"),
                }
            }
            if let Some(id) = delete {
                if let Err(e) = lib.remove(id) {
                    self.error = format!("Couldn’t delete this book\n{e:#}");
                }
                self.selected = None;
                dismiss = true;
                changed = true;
            }
            if !paths.is_empty() {
                if let Some(parent) = paths[0].parent() {
                    let _ = lib.db.execute(
                        "REPLACE INTO state VALUES('folder',?)",
                        [parent.to_string_lossy()],
                    );
                }
                let mut errors = vec![];
                for path in paths {
                    match lib.import(&path) {
                        Ok(id) => {
                            self.selected = Some(id);
                            self.scroll = true;
                            changed = true;
                        }
                        Err(e) => errors.push((
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            format!("{e:#}"),
                        )),
                    }
                }
                if let [(name, reason)] = errors.as_slice() {
                    self.error = format!("Couldn’t add “{name}”\n{reason}");
                } else if !errors.is_empty() {
                    let mut details = errors
                        .iter()
                        .take(5)
                        .map(|(name, reason)| format!("{name}\n{reason}"))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if errors.len() > 5 {
                        details += &format!("\n\nand {} more", errors.len() - 5);
                    }
                    self.error = format!("Couldn’t add {} books\n{details}", errors.len());
                }
            }
            let typed = self.naming.as_ref().map_or("", |n| n.1.as_str());
            if changed || !self.lettered || !typed.is_ascii() {
                self.lettered = true;
                let folder = lib.folder.to_string_lossy();
                let page = self
                    .reader
                    .as_ref()
                    .filter(|_| open.is_some())
                    .map_or("", |r| r.src.as_str());
                #[cfg(windows)]
                let font_dir = env::var_os("WINDIR").map(|dir| PathBuf::from(dir).join("Fonts"));
                #[cfg(target_os = "macos")]
                let font_dir = Some(PathBuf::from("/System/Library/Fonts"));
                #[cfg(target_os = "linux")]
                let font_dir = Some(PathBuf::from("/usr/share/fonts"));
                if let Some(font_dir) = font_dir {
                    #[cfg(windows)]
                    let fonts = [
                        ("YuGothR.ttc", '\u{3040}'..='\u{30ff}'),
                        ("msyh.ttc", '\u{3400}'..='\u{9fff}'),
                        ("malgun.ttf", '\u{ac00}'..='\u{d7af}'),
                        ("segoeui.ttf", '\u{250}'..='\u{36f}'),
                        ("segoeui.ttf", '\u{531}'..='\u{10ff}'),
                        ("seguisym.ttf", '\u{2016}'..='\u{2bff}'),
                    ];
                    #[cfg(target_os = "macos")]
                    let fonts = [
                        ("ヒラギノ角ゴシック W3.ttc", '\u{3040}'..='\u{30ff}'),
                        ("PingFang.ttc", '\u{3400}'..='\u{9fff}'),
                        ("Hiragino Sans GB.ttc", '\u{3400}'..='\u{9fff}'),
                        ("Supplemental/Arial Unicode.ttf", '\u{3400}'..='\u{9fff}'),
                        ("AppleSDGothicNeo.ttc", '\u{ac00}'..='\u{d7af}'),
                        ("Supplemental/Arial Unicode.ttf", '\u{250}'..='\u{2bff}'),
                    ];
                    #[cfg(target_os = "linux")]
                    let fonts = [
                        (
                            "opentype/noto/NotoSansCJK-Regular.ttc",
                            '\u{3040}'..='\u{30ff}',
                        ),
                        (
                            "opentype/noto/NotoSansCJK-Regular.ttc",
                            '\u{3400}'..='\u{9fff}',
                        ),
                        (
                            "opentype/noto/NotoSansCJK-Regular.ttc",
                            '\u{ac00}'..='\u{d7af}',
                        ),
                        ("truetype/dejavu/DejaVuSans.ttf", '\u{250}'..='\u{2bff}'),
                    ];
                    let mut faces = vec![FontId::proportional(13.)];
                    let reading = FontFamily::Name("Regular".into());
                    if ctx.fonts(|f| f.families().contains(&reading)) {
                        faces.push(FontId::new(13., reading));
                    }
                    let mut loaded: Vec<&str> = ctx.fonts(|f| {
                        let state = f.lock();
                        let data = &state.fonts.definitions().font_data;
                        let names = fonts.iter().map(|font| font.0);
                        names.filter(|name| data.contains_key(*name)).collect()
                    });
                    for (name, range) in &fonts {
                        let covered = fonts.iter().any(|(other, letters)| {
                            (other == name || letters == range) && loaded.contains(other)
                        });
                        let mut words = page
                            .chars()
                            .chain(typed.chars())
                            .chain(folder.chars())
                            .chain(
                                lib.books
                                    .iter()
                                    .flat_map(|b| b.title.chars().chain(b.author.chars())),
                            );
                        if !covered
                            && words.any(|c| {
                                range.contains(&c)
                                    && !ctx.fonts(|f| faces.iter().all(|id| f.has_glyph(id, c)))
                            })
                            && let Ok(bytes) = fs::read(font_dir.join(name))
                        {
                            loaded.push(name);
                            let families = [
                                "Regular",
                                "Bold",
                                "Italic",
                                "BoldItalic",
                                "Inter",
                                "Medium",
                                "SemiBold",
                                "Strong",
                                "Display",
                            ]
                            .into_iter()
                            .map(|s| FontFamily::Name(s.into()))
                            .chain([FontFamily::Proportional])
                            .map(|family| epaint::text::InsertFontFamily {
                                family,
                                priority: epaint::text::FontPriority::Lowest,
                            })
                            .collect();
                            ctx.add_font(epaint::text::FontInsert::new(
                                name,
                                FontData::from_owned(bytes),
                                families,
                            ));
                        }
                    }
                }
            }
        }
        if dismiss {
            self.dialog = Dialog::None;
            ctx.request_repaint();
        }
        if quit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if changed {
            self.fade.clear();
            let area = self.fade_area.take();
            self.start = Instant::now();
            if animate {
                self.fade = ctx.graphics(|g| {
                    g.get(layer)
                        .map(|p| p.all_entries().cloned().collect())
                        .unwrap_or_default()
                });
                if let Some(area) = area {
                    for shape in &mut self.fade {
                        shape.clip_rect = shape.clip_rect.intersect(area);
                    }
                }
            }
            ctx.request_repaint();
        } else if !self.fade.is_empty() {
            if first_page {
                self.start = Instant::now();
            }
            let t = self.start.elapsed().as_secs_f32() / self.fade_time;
            if t >= 1.
                || !animate
                || ctx.input(|i| {
                    i.pointer.any_pressed()
                        || i.raw_scroll_delta != Vec2::ZERO
                        || i.events
                            .iter()
                            .any(|e| matches!(e, Event::Key { pressed: true, .. }))
                })
            {
                self.fade.clear();
                self.textures.clear();
            } else {
                let mut painter = ctx.layer_painter(layer);
                painter.set_opacity(if self.opening {
                    1. - t * t * (3. - 2. * t)
                } else {
                    (1. + 7. * t) * (-7. * t).exp()
                });
                for shape in &self.fade {
                    painter.set_clip_rect(shape.clip_rect);
                    painter.add(shape.shape.clone());
                }
                ctx.request_repaint();
            }
        } else {
            self.textures.clear();
        }
        {
            let now = Instant::now();
            let panel = LayerId::new(Order::Foreground, Id::new("appearance"));
            let foreground: Vec<LayerId> = ctx.memory(|m| {
                m.layer_ids()
                    .filter(|l| l.order == Order::Foreground)
                    .collect()
            });
            let foreground: Vec<LayerId> = foreground
                .into_iter()
                .filter(|l| ctx.graphics(|g| g.get(*l).is_some_and(|p| p.next_idx().0 > 0)))
                .collect();
            for layer in &foreground {
                let since = self.shown.get(layer).map_or(now, |s| s.1);
                let alert = layer.id == Id::new("confirm") || layer.id == Id::new("error");
                let t = now.duration_since(since).as_secs_f32() / if alert { 0.17 } else { 0.125 };
                if *layer != panel && animate && t < 1. {
                    let low = if alert { 0.1 } else { 0.15 };
                    let o = low + (1. - low) * (1. - (1. - t).powi(3));
                    #[cfg(feature = "isolated")]
                    if self.home.join("smoke").exists() {
                        use std::io::Write;
                        let _ = fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(self.home.join("overlays"))
                            .and_then(|mut f| writeln!(f, "menu {o:.3}"));
                    }
                    ctx.graphics_mut(|g| {
                        if let Some(list) = g.get_mut(*layer) {
                            for index in 0..list.next_idx().0 {
                                list.mutate_shape(layers::ShapeIdx(index), |clipped| {
                                    epaint::shape_transform::adjust_colors(
                                        &mut clipped.shape,
                                        move |c| {
                                            if *c != Color32::PLACEHOLDER {
                                                *c = c.gamma_multiply(o);
                                            }
                                        },
                                    );
                                });
                            }
                        }
                    });
                    ctx.request_repaint();
                }
            }
            let mut present = HashMap::new();
            for layer in foreground {
                let shapes: Vec<epaint::ClippedShape> = ctx.graphics(|g| {
                    g.get(layer)
                        .map(|p| p.all_entries().cloned().collect())
                        .unwrap_or_default()
                });
                if !self.shown.contains_key(&layer) {
                    self.dismissal = None;
                }
                let since = self.shown.get(&layer).map_or(now, |s| s.1);
                present.insert(layer, (shapes, since));
            }
            let page = self.reader.as_ref().map_or(0, |r| r.colors);
            let open = self.reader.as_ref().is_some_and(|r| r.panel);
            if !open {
                self.slide = None;
            } else if page != self.page_seen
                && animate
                && present.contains_key(&panel)
                && let Some((old, _)) = self.shown.get(&panel)
                && let Some(area) = ctx.memory(|m| m.area_rect(Id::new("appearance")))
            {
                self.slide = Some((
                    old.clone(),
                    now,
                    if page == 0 { 20. } else { -20. },
                    area.shrink(10.),
                ));
            }
            self.page_seen = page;
            for (layer, (shapes, _)) in self.shown.drain() {
                if !present.contains_key(&layer) && animate {
                    self.dismissal = Some((shapes, now));
                }
            }
            self.shown = present;
            #[cfg(feature = "isolated")]
            if self.home.join("smoke").exists()
                && (self.dismissal.is_some() || self.slide.is_some())
            {
                use std::io::Write;
                let _ = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.home.join("overlays"))
                    .and_then(|mut f| {
                        writeln!(
                            f,
                            "{}{}",
                            if self.dismissal.is_some() {
                                "dismissal "
                            } else {
                                ""
                            },
                            if self.slide.is_some() { "slide" } else { "" }
                        )
                    });
            }
            if let Some((shapes, since)) = &self.dismissal {
                let t = now.duration_since(*since).as_secs_f32() / 0.135;
                if t >= 1. || !animate {
                    self.dismissal = None;
                } else {
                    let mut painter =
                        ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("dismissal")));
                    painter.set_opacity((1. + 7. * t) * (-7. * t).exp());
                    for shape in shapes {
                        painter.set_clip_rect(shape.clip_rect);
                        painter.add(shape.shape.clone());
                    }
                    ctx.request_repaint();
                }
            }
            if let Some((shapes, since, travel, area)) = &self.slide {
                let t = now.duration_since(*since).as_secs_f32() / 0.18;
                if t >= 1. || !animate {
                    self.slide = None;
                } else {
                    let o = (1. + 7. * t) * (-7. * t).exp();
                    let mut painter =
                        ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("slide")));
                    painter.set_opacity(o);
                    for shape in shapes {
                        painter.set_clip_rect(shape.clip_rect.intersect(*area));
                        let mut moved = shape.shape.clone();
                        moved.translate(vec2(travel * (1. - o), 0.));
                        painter.add(moved);
                    }
                    ctx.request_repaint();
                }
            }
        }
        if !drifts.is_empty() {
            let [tw, th] = ctx.fonts(|f| f.font_image_size()).map(|n| n as f32);
            let ratio = ctx.pixels_per_point();
            ctx.graphics_mut(|g| {
                for (layer, first, last, shift) in drifts {
                    let list = g.entry(layer);
                    for index in first..last {
                        list.mutate_shape(layers::ShapeIdx(index), |clipped| {
                            let shape = std::mem::replace(&mut clipped.shape, Shape::Noop);
                            clipped.shape = if let Shape::Text(text) = shape {
                                let origin = pos2(
                                    (text.pos.x * ratio).round() / ratio,
                                    (text.pos.y * ratio).round() / ratio,
                                ) + shift;
                                let mut mesh = Mesh::default();
                                for row in &text.galley.rows {
                                    let at = origin + row.pos.to_vec2();
                                    let start = mesh.vertices.len() as u32;
                                    let glyphs = &row.visuals.glyph_vertex_range;
                                    for (i, vertex) in row.visuals.mesh.vertices.iter().enumerate()
                                    {
                                        let mut color = vertex.color;
                                        if let Some(over) = text.override_text_color {
                                            if glyphs.contains(&i) {
                                                color = over;
                                            }
                                        } else if color == Color32::PLACEHOLDER {
                                            color = text.fallback_color;
                                        }
                                        if text.opacity_factor < 1. {
                                            color = color.gamma_multiply(text.opacity_factor);
                                        }
                                        let mut pos = at + vertex.pos.to_vec2();
                                        let mut uv = vertex.uv;
                                        if glyphs.contains(&i) && glyphs.len() % 4 == 0 {
                                            let grow = if (i - glyphs.start) % 4 < 2 {
                                                -0.5
                                            } else {
                                                0.5
                                            };
                                            if shift.x != 0. {
                                                let side =
                                                    if matches!((i - glyphs.start) % 4, 0 | 3) {
                                                        -0.5
                                                    } else {
                                                        0.5
                                                    };
                                                pos.x += side / ratio;
                                                uv.x += side;
                                            }
                                            if shift.y != 0. {
                                                pos.y += grow / ratio;
                                                uv.y += grow;
                                            }
                                        }
                                        mesh.vertices.push(epaint::Vertex {
                                            pos,
                                            uv: pos2(uv.x / tw, uv.y / th),
                                            color,
                                        });
                                    }
                                    mesh.indices
                                        .extend(row.visuals.mesh.indices.iter().map(|n| n + start));
                                }
                                Shape::mesh(mesh)
                            } else {
                                let mut shape = shape;
                                shape.translate(shift);
                                shape
                            };
                        });
                    }
                }
            });
        }
    }
}
