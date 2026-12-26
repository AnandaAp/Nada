use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};

use single_instance::SingleInstance;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

pub use nada_core::{
    AudioOption, HomeItem, HomeSection, StreamsResponse, Track, VideoOption,
};
pub use nada_server::{
    bg_engine, parse_community_home, proxy, resolve_storage_dir, streams, Backend,
};

pub mod eq;
pub mod icons;
pub mod library;
pub mod lyrics;
pub mod media;
pub mod offline;
pub mod profile;
pub mod remote;
pub mod ui;
pub mod updater;

fn load_embedded_icons() -> (Option<egui::IconData>, Option<Icon>) {
    const WINDOW_PNG: &[u8] = include_bytes!("../icons/64x64.png");
    const TRAY_PNG: &[u8] = include_bytes!("../icons/32x32.png");

    let egui_icon = image::load_from_memory(WINDOW_PNG).ok().map(|img| {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        egui::IconData {
            rgba: rgba.into_raw(),
            width: w,
            height: h,
        }
    });

    let tray_icon = image::load_from_memory(TRAY_PNG).ok().and_then(|img| {
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        Icon::from_rgba(rgba.into_raw(), w, h).ok()
    });

    (egui_icon, tray_icon)
}

#[cfg(windows)]
fn apply_win32_window_icons(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, IsWindow, LoadImageW, SendMessageW, SetClassLongPtrW, GCLP_HICON,
        GCLP_HICONSM, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LR_DEFAULTSIZE,
        LR_SHARED, WM_SETICON,
    };

    const WINDOW_PNG: &[u8] = include_bytes!("../icons/64x64.png");
    let Ok(wh) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = wh.as_raw() else {
        return;
    };
    let hwnd_raw = h.hwnd.get();

    let apply_now = move |hwnd_val: isize| {
        let hwnd = hwnd_val as *mut core::ffi::c_void;
        unsafe {
            if IsWindow(hwnd) == 0 {
                return;
            }
            let hmod = GetModuleHandleW(std::ptr::null());
            // Use LR_DEFAULTSIZE so Windows selects the exact system taskbar icon size (SM_CXICON)
            let mut big = LoadImageW(
                hmod,
                1usize as *const u16,
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            );
            if big.is_null() {
                big = CreateIconFromResourceEx(
                    WINDOW_PNG.as_ptr(),
                    WINDOW_PNG.len() as u32,
                    1,
                    0x0003_0000,
                    48,
                    48,
                    LR_DEFAULTCOLOR,
                );
            }

            let mut small = LoadImageW(
                hmod,
                1usize as *const u16,
                IMAGE_ICON,
                16,
                16,
                LR_SHARED,
            );
            if small.is_null() {
                small = big;
            }

            if !big.is_null() {
                SetClassLongPtrW(hwnd, GCLP_HICON, big as isize);
                SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
            }
            if !small.is_null() {
                SetClassLongPtrW(hwnd, GCLP_HICONSM, small as isize);
                SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
            }
        }
    };

    apply_now(hwnd_raw);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(350));
        apply_now(hwnd_raw);
    });
}

#[cfg(windows)]
pub(crate) mod run_at_startup {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "Nada";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_key() -> Option<HKEY> {
        let sub = wide(RUN_KEY);
        let mut key: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_READ | KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        (status == ERROR_SUCCESS).then_some(key)
    }

    pub fn is_enabled() -> bool {
        let Some(key) = open_key() else {
            return false;
        };
        let name = wide(VALUE_NAME);
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        unsafe { RegCloseKey(key) };
        status == ERROR_SUCCESS
    }

    pub fn set_enabled(enabled: bool) -> bool {
        let Some(key) = open_key() else {
            return false;
        };
        let name = wide(VALUE_NAME);
        let status = if enabled {
            let cmd = match std::env::current_exe() {
                Ok(exe) => wide(&format!("\"{}\"", exe.display())),
                Err(_) => {
                    unsafe { RegCloseKey(key) };
                    return false;
                }
            };
            unsafe {
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    cmd.as_ptr() as *const u8,
                    (cmd.len() * 2) as u32,
                )
            }
        } else {
            unsafe { RegDeleteValueW(key, name.as_ptr()) }
        };
        unsafe { RegCloseKey(key) };
        status == ERROR_SUCCESS
    }
}

#[cfg(not(windows))]
pub(crate) mod run_at_startup {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set_enabled(_enabled: bool) -> bool {
        false
    }
}

fn generate_wake_token() -> Option<String> {
    use std::fmt::Write as _;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    Some(out)
}

fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn verify_wake_stream(stream: &mut std::net::TcpStream, expected_token: &str) -> bool {
    use std::io::Read;
    if expected_token.is_empty() {
        return false;
    }
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; 64];
    while buf.len() < 256 {
        let to_read = (256 - buf.len()).min(chunk.len());
        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.contains(&b'\n') {
                    break;
                }
            }
            Err(_) => return false,
        }
    }
    if buf.len() >= 256 && !buf.contains(&b'\n') {
        return false;
    }
    let Ok(text) = std::str::from_utf8(&buf) else {
        return false;
    };
    let line = text.trim_end_matches(['\r', '\n']);
    let Some(got_token) = line.strip_prefix("SHOW ") else {
        return false;
    };
    constant_time_eq_bytes(got_token.as_bytes(), expected_token.as_bytes())
}

fn try_wake_existing_instance(wake_port_path: &std::path::Path) {
    let Ok(raw) = std::fs::read_to_string(wake_port_path) else {
        return;
    };
    let Some((port_str, token)) = raw.trim().split_once(':') else {
        return;
    };
    let Ok(port) = port_str.parse::<u16>() else {
        return;
    };
    if token.is_empty() {
        return;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    if let Ok(mut stream) =
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500))
    {
        use std::io::Write;
        let msg = format!("SHOW {token}\n");
        let _ = stream.write_all(msg.as_bytes());
        let _ = stream.flush();
    }
}

fn start_wake_listener(wake_port_path: &std::path::Path) -> Option<(std::net::TcpListener, String)> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = generate_wake_token()?;
    if let Some(parent) = wake_port_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(wake_port_path, format!("{port}:{token}"));
    Some((listener, token))
}

pub fn run() {
    let storage_dir = resolve_storage_dir();
    let wake_port_file = storage_dir.join("wake.port");

    let instance = SingleInstance::new("com.anand.nada.single_instance");
    if let Ok(inst) = &instance {
        if !inst.is_single() {
            try_wake_existing_instance(&wake_port_file);
            return;
        }
    }

    let wake_listener = start_wake_listener(&wake_port_file);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");

    let backend = Arc::new(
        remote::DesktopBackend::init_from_env_or_local(storage_dir, rt.handle().clone())
            .expect("failed to initialize Nada backend"),
    );

    let (egui_icon, tray_icon_img) = load_embedded_icons();
    let (tray_tx, tray_rx) = mpsc::channel::<ui::TrayCmd>();
    let allow_quit = Arc::new(AtomicBool::new(false));

    // Set up native OS system tray (Buka Nada / Play-Pause / Run at startup / Keluar).
    // IMPORTANT: `tray_handle` MUST live in `run()` for the entire lifetime of `eframe::run_native`
    // (NOT moved into the AppCreator closure where it would be dropped immediately after startup).
    let menu = Menu::new();
    let show_item = MenuItem::new("Buka Nada", true, None);
    let toggle_item = MenuItem::new("Play / Pause", true, None);
    let startup_item = CheckMenuItem::new(
        "Jalankan saat startup",
        true,
        run_at_startup::is_enabled(),
        None,
    );
    let tray_close_item = CheckMenuItem::new("Jalankan di system tray", true, false, None);
    let check_update_item = MenuItem::new("Cek pembaruan", true, None);
    let quit_item = MenuItem::new("Keluar", true, None);
    let show_id = show_item.id().clone();
    let toggle_id = toggle_item.id().clone();
    let startup_id = startup_item.id().clone();
    let tray_close_id = tray_close_item.id().clone();
    let check_update_id = check_update_item.id().clone();
    let quit_id = quit_item.id().clone();
    let _ = menu.append_items(&[
        &show_item,
        &toggle_item,
        &startup_item,
        &tray_close_item,
        &check_update_item,
        &quit_item,
    ]);

    let mut tray_builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Nada");
    if let Some(ic) = tray_icon_img {
        tray_builder = tray_builder.with_icon(ic);
    }
    let tray_handle = tray_builder.build().ok();
    let has_tray = tray_handle.is_some();

    let rt_handle = rt.handle().clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("com.anand.nada")
        .with_title("Nada")
        .with_inner_size([430.0, 640.0])
        .with_min_inner_size([430.0, 520.0])
        .with_max_inner_size([3840.0, 2160.0])
        .with_maximize_button(true)
        .with_decorations(false)
        .with_transparent(true);
    if let Some(ic) = egui_icon {
        viewport = viewport.with_icon(Arc::new(ic));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    let run_res = eframe::run_native(
        "Nada",
        native_options,
        Box::new(move |cc| {
            #[cfg(windows)]
            apply_win32_window_icons(cc);

            // Wake-up listener thread: restores & focuses the window when a second instance is launched.
            if let Some((listener, wake_token)) = wake_listener {
                let ctx_wake = cc.egui_ctx.clone();
                let tx_wake = tray_tx.clone();
                std::thread::spawn(move || {
                    for mut stream in listener.incoming().flatten() {
                        let valid = verify_wake_stream(&mut stream, &wake_token);
                        drop(stream);
                        if valid {
                            let _ = tx_wake.send(ui::TrayCmd::ShowWindow);
                            ctx_wake.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ctx_wake.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            ctx_wake.send_viewport_cmd(egui::ViewportCommand::Focus);
                            ctx_wake.request_repaint();
                        }
                    }
                });
            }

            let ctx_menu = cc.egui_ctx.clone();
            let tx_menu = tray_tx.clone();
            let allow_quit_menu = allow_quit.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                if event.id == show_id {
                    let _ = tx_menu.send(ui::TrayCmd::ShowWindow);
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Focus);
                } else if event.id == toggle_id {
                    let _ = tx_menu.send(ui::TrayCmd::TogglePlay);
                } else if event.id == startup_id {
                    let _ = tx_menu.send(ui::TrayCmd::ToggleStartup);
                } else if event.id == tray_close_id {
                    let _ = tx_menu.send(ui::TrayCmd::ToggleCloseToTray);
                } else if event.id == check_update_id {
                    let _ = tx_menu.send(ui::TrayCmd::CheckUpdates);
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Focus);
                } else if event.id == quit_id {
                    allow_quit_menu.store(true, std::sync::atomic::Ordering::Release);
                    let _ = tx_menu.send(ui::TrayCmd::Quit);
                    ctx_menu.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ctx_menu.request_repaint();
            })));

            let ctx_tray = cc.egui_ctx.clone();
            let tx_tray = tray_tx.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = tx_tray.send(ui::TrayCmd::ShowWindow);
                    ctx_tray.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_tray.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx_tray.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx_tray.request_repaint();
                }
            }));

            let tooltip_cb: Option<Box<dyn Fn(&str) + Send>> = None;

            Ok(Box::new(ui::NadaApp::new(
                cc,
                backend,
                rt_handle,
                tray_rx,
                tooltip_cb,
                startup_item,
                tray_close_item,
                allow_quit,
                has_tray,
            )))
        }),
    );

    let _ = std::fs::remove_file(&wake_port_file);
    drop(tray_handle);
    drop(instance);
    rt.shutdown_background();

    run_res.expect("error while running Nada native desktop UI");
    std::process::exit(0);
}

#[cfg(test)]
mod home_tests {
    use super::parse_community_home;
    use serde_json::json;

    #[test]
    fn ignores_unrelated_shelf() {
        let unrelated = json!({
            "musicCarouselShelfRenderer": {
                "header": { "musicCarouselShelfBasicHeaderRenderer": {
                    "title": { "runs": [{
                        "text": "Recommended playlists",
                        "navigationEndpoint": { "text": "Trending community playlists" }
                    }] }
                } },
                "contents": [{ "musicTwoRowItemRenderer": {
                    "title": { "runs": [{ "text": "Not trending" }] },
                    "navigationEndpoint": { "browseEndpoint": { "browseId": "VLwrong" } }
                } }]
            }
        });
        assert!(parse_community_home(&unrelated).is_err());
        let response = json!({ "contents": { "nested": [unrelated, {
            "musicCarouselShelfRenderer": {
                "header": { "musicCarouselShelfBasicHeaderRenderer": {
                    "title": { "runs": [
                        { "text": "Trending community " }, { "text": "playlists" }
                    ] }
                } },
                "contents": []
            }
        }] } });
        assert!(parse_community_home(&response).unwrap().is_empty());
    }

    #[test]
    fn maps_playlist_card_safely() {
        let card = json!({ "musicTwoRowItemRenderer": {
            "title": { "runs": [
                { "text": "Community ", "navigationEndpoint": { "text": "Ignore me" } },
                { "text": "mix" }
            ] },
            "subtitle": { "runs": [{ "text": "Playlist" }, { "text": " â€¢ " }, { "text": "Curator" }] },
            "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLcommunity" } },
            "thumbnailRenderer": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                null,
                { "width": 9999, "url": 7 },
                { "width": 9998, "url": "" },
                { "width": 120, "url": "https://example.com/small.jpg" },
                { "width": 600, "url": "https://example.com/large.jpg" }
            ] } } }
        } });
        let mut cards = vec![
            json!(null),
            json!({ "musicTwoRowItemRenderer": {} }),
            json!({ "musicTwoRowItemRenderer": {
                "title": { "runs": [{ "text": "Empty ID" }] },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "VL" } }
            } }),
            json!({ "musicTwoRowItemRenderer": {
                "title": { "runs": [{ "text": "Album" }] },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREalbum" } }
            } }),
            card.clone(),
            json!({ "musicTwoRowItemRenderer": {
                "title": { "runs": [null, { "text": 42 }, { "text": "No cover" }] },
                "subtitle": { "runs": "invalid" },
                "navigationEndpoint": { "browseEndpoint": { "browseId": "VLPLbare" } },
                "thumbnailRenderer": null
            } }),
        ];
        cards.extend(std::iter::repeat(card).take(8));
        let response = json!({ "musicCarouselShelfRenderer": {
            "header": { "musicCarouselShelfBasicHeaderRenderer": {
                "title": { "runs": [{ "text": "Trending community playlists" }] }
            } },
            "contents": cards
        } });
        let items = parse_community_home(&response).unwrap();
        assert_eq!(items.len(), 8);
        let item = items.first().unwrap();
        assert_eq!(item.id, "PLcommunity");
        assert_eq!(item.name, "Community mix");
        assert_eq!(item.artist, "Playlist â€¢ Curator");
        assert_eq!(item.cover.as_deref(), Some("https://example.com/large.jpg"));
        assert_eq!(item.kind, "playlist");
        assert_eq!(item.duration, None);
        assert!(!item.video);
        let bare = items.get(1).unwrap();
        assert_eq!(bare.id, "PLbare");
        assert_eq!(bare.name, "No cover");
        assert!(bare.artist.is_empty());
        assert!(bare.cover.is_none());
    }

    #[test]
    fn wake_token_persists_and_verifies_constant_time() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("nada-wake-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let wake_path = dir.join("wake.port");

        let (listener, token) = super::start_wake_listener(&wake_path).unwrap();
        assert_eq!(token.len(), 64);
        let persisted = std::fs::read_to_string(&wake_path).unwrap();
        let (port_str, saved_tok) = persisted.trim().split_once(':').unwrap();
        assert_eq!(
            port_str.parse::<u16>().unwrap(),
            listener.local_addr().unwrap().port()
        );
        assert_eq!(saved_tok, token);

        let port = listener.local_addr().unwrap().port();

        // Valid roundtrip via try_wake_existing_instance
        let t_valid = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let valid = super::verify_wake_stream(&mut s, &token);
            assert!(valid, "try_wake_existing_instance must pass token verification");

            // Wrong token rejected
            let (mut s_bad, _) = listener.accept().unwrap();
            assert!(!super::verify_wake_stream(&mut s_bad, &token));

            // Missing SHOW prefix rejected
            let (mut s_noprefix, _) = listener.accept().unwrap();
            assert!(!super::verify_wake_stream(&mut s_noprefix, &token));

            // Oversized > 256 bytes rejected
            let (mut s_big, _) = listener.accept().unwrap();
            assert!(!super::verify_wake_stream(&mut s_big, &token));
        });

        super::try_wake_existing_instance(&wake_path);

        let mut c1 = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c1.write_all(format!("SHOW {}\n", "0".repeat(64)).as_bytes())
            .unwrap();
        drop(c1);

        let mut c2 = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c2.write_all(format!("{saved_tok}\n").as_bytes()).unwrap();
        drop(c2);

        let mut c3 = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        c3.write_all(&vec![b'A'; 300]).unwrap();
        drop(c3);

        t_valid.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
