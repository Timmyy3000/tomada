//! A trial, not part of Tomada: what a small always-on-top window can do beside the editor's.
use std::{process::Command, thread::sleep, time::Duration};
use tauri::{webview::NewWindowResponse, AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

fn s(n: u64) { sleep(Duration::from_secs(n)) }

#[tauri::command]
fn say(what: String, value: String) { println!("PROBE {what}: {value}") }

#[tauri::command(async)]
fn memory(when: String) {
    #[cfg(windows)]
    let out = Command::new("powershell").args(["-NoProfile", "-Command", "$p=Get-Process msedgewebview2 -EA 0; \"$($p.Count) browser processes, $([int](($p|measure PrivateMemorySize64 -Sum).Sum/1MB)) MB private\""]).output();
    #[cfg(not(windows))]
    let out = Command::new("sh").args(["-c", "ps -axo rss,comm | grep -i 'WebKit.WebContent\\|WebKit.GPU' | awk '{n++;m+=$1} END {print n\" browser processes, \"m/1024\" MB\"}'"]).output();
    println!("PROBE memory, {when}: {}", out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default());
}

#[tauri::command(async)]
fn place(app: AppHandle) {
    let w = app.get_webview_window("float").expect("the small window");
    let _ = w.set_position(tauri::LogicalPosition::new(200.0, 200.0));
    println!("PROBE on top: {:?}, decorated: {:?}, size {:?}", w.is_always_on_top(), w.is_decorated(), w.inner_size());
}

#[tauri::command(async)]
fn editor(app: AppHandle, show: bool, page: bool) {
    let w = app.get_webview_window("main").unwrap();
    if show { let _ = w.show(); if page { let _ = w.as_ref().show(); } }
    else { if page { let _ = w.as_ref().hide(); } let _ = w.hide(); }
}

fn picture(name: &str) {
    #[cfg(windows)]
    let _ = Command::new("powershell").args(["-NoProfile", "-Command", &format!("Add-Type -A System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; [Drawing.Graphics]::FromImage($i).CopyFromScreen(0,0,0,0,$i.Size); $i.Save(\"$pwd\\{name}.png\")")]).status();
    #[cfg(target_os = "macos")]
    let _ = Command::new("screencapture").args(["-x", &format!("{name}.png")]).status();
}

#[cfg(windows)]
fn state(w: &WebviewWindow, name: &str) {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::*};
    let (p, z) = (w.outer_position().unwrap(), w.outer_size().unwrap());
    let mine = w.hwnd().unwrap().0 as isize;
    unsafe {
        let at = GetAncestor(WindowFromPoint(POINT { x: p.x + z.width as i32 / 2, y: p.y + z.height as i32 / 2 }), GA_ROOT);
        let front = GetForegroundWindow();
        let mut t = [0u16; 64];
        let n = GetWindowTextW(front, &mut t);
        println!("PROBE {name}: small window seen {}, in front: {:?}", at.0 as isize == mine, String::from_utf16_lossy(&t[..n as usize]));
    }
}

#[cfg(target_os = "macos")]
fn state(w: &WebviewWindow, name: &str) {
    use objc2::{msg_send, runtime::AnyObject};
    let (w2, name) = (w.clone(), name.to_string());
    let _ = w.run_on_main_thread(move || unsafe {
        let n = w2.ns_window().unwrap() as *mut AnyObject;
        let here: bool = msg_send![n, isOnActiveSpace];
        let seen: usize = msg_send![n, occlusionState];
        let level: isize = msg_send![n, level];
        println!("PROBE {name}: on the space in view {here}, seen {}, level {level}", seen & 2 != 0);
    });
    s(1);
}

static DRAWING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[tauri::command]
fn stop_drawing() { DRAWING.store(false, std::sync::atomic::Ordering::SeqCst) }

/// Processor seconds the browser's processes have used so far.
#[tauri::command(async)]
fn cpu() -> f64 {
    #[cfg(windows)]
    let out = Command::new("powershell").args(["-NoProfile", "-Command", "((Get-Process msedgewebview2,float-probe -EA 0)|measure CPU -Sum).Sum.ToString([cultureinfo]::InvariantCulture)"]).output();
    #[cfg(not(windows))]
    let out = Command::new("sh").args(["-c", "ps -axo time,comm | grep -i 'WebKit\\|float-probe' | awk '{n=split($1,t,\":\"); s+=t[n]+60*t[n-1]} END {print s}'"]).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(-1.0)
}

/// Memory the app shares with the editor's page, as the live preview does: here it draws the frames itself, 60 a second.
#[tauri::command(async)]
fn share(app: AppHandle) -> bool {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        use windows::core::{Interface, HSTRING};
        let (tell, hear) = std::sync::mpsc::channel();
        let w = app.get_webview_window("main").unwrap();
        let _ = w.with_webview(move |page| unsafe {
            let make = || -> windows::core::Result<usize> {
                let b = page.environment().cast::<ICoreWebView2Environment12>()?.CreateSharedBuffer(64 + 960 * 540 * 4)?;
                let mut at = std::ptr::null_mut();
                b.Buffer(&mut at)?;
                page.controller().CoreWebView2()?.cast::<ICoreWebView2_17>()?.PostSharedBufferToScript(&b, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE, &HSTRING::from("{}"))?;
                std::mem::forget(b);
                Ok(at as usize)
            };
            let _ = tell.send(make());
        });
        let Ok(Ok(at)) = hear.recv() else { return false };
        std::thread::spawn(move || {
            let all = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, 64 + 960 * 540 * 4) };
            for n in 1u32.. {
                if !DRAWING.load(std::sync::atomic::Ordering::SeqCst) { return }
                for p in all[64..].chunks_exact_mut(4) { p.copy_from_slice(&[(n % 200) as u8, 90, 40, 255]) }
                all[..4].copy_from_slice(&n.to_le_bytes());
                sleep(Duration::from_millis(16));
            }
        });
        true
    }
    #[cfg(not(windows))]
    { let _ = app; false }
}

/// The small window as the app would make it on a Mac: a panel that is beside any program, with round corners of its own.
#[cfg(target_os = "macos")]
fn as_panel(w: &WebviewWindow) {
    use objc2::{class, ffi::object_setClass, msg_send, runtime::AnyObject};
    let w2 = w.clone();
    let _ = w.run_on_main_thread(move || unsafe {
        let n = w2.ns_window().unwrap() as *mut AnyObject;
        object_setClass(n.cast(), (class!(NSPanel) as *const objc2::runtime::AnyClass).cast());
        let mask: usize = msg_send![n, styleMask];
        let _: () = msg_send![n, setStyleMask: mask | (1usize << 7)];
        let _: () = msg_send![n, setHidesOnDeactivate: false];
        // On every space, and beside a program that is full screen.
        let _: () = msg_send![n, setCollectionBehavior: 1usize | 256];
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![n, setOpaque: false];
        let _: () = msg_send![n, setBackgroundColor: clear];
        let view: *mut AnyObject = msg_send![n, contentView];
        let _: () = msg_send![view, setWantsLayer: true];
        let layer: *mut AnyObject = msg_send![view, layer];
        let _: () = msg_send![layer, setCornerRadius: 14.0f64];
        let _: () = msg_send![layer, setMasksToBounds: true];
        let _: () = msg_send![n, orderFrontRegardless];
    });
    s(1);
}

#[tauri::command(async)]
fn panel(app: AppHandle) {
    #[cfg(target_os = "macos")]
    as_panel(&app.get_webview_window("float").unwrap());
    let _ = app;
}

/// Another program full screen, in a process of its own.
#[tauri::command(async)]
fn over(app: AppHandle) {
    let w = app.get_webview_window("float").unwrap();
    state(&w, "before");
    picture("1-before");
    let mut other = Command::new(std::env::current_exe().unwrap()).arg("full").spawn().unwrap();
    s(8);
    state(&w, "over full screen, as Tauri makes it");
    picture("2-over-full-screen");
    #[cfg(target_os = "macos")]
    {
        let _ = w.set_position(tauri::LogicalPosition::new(260.0, 240.0));
        let _ = w.set_size(tauri::LogicalSize::new(640.0, 360.0));
        s(2);
        state(&w, "moved and sized there");
        picture("3-moved");
        println!("PROBE where: {:?} {:?}", w.outer_position(), w.outer_size());
    }
    std::thread::spawn(move || { s(8); let _ = other.kill(); let _ = other.wait(); });
}

#[tauri::command]
fn awake() -> bool { std::env::args().any(|a| a == "awake") }

#[tauri::command]
fn done() { println!("PROBE done"); std::process::exit(0) }

fn main() {
    let full = std::env::args().nth(1).as_deref() == Some("full");
    std::thread::spawn(|| { s(150); println!("PROBE FAILED: too slow"); std::process::exit(1) });
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![say, memory, place, editor, over, done, cpu, share, awake, stop_drawing, panel])
        .setup(move |app| {
            if full {
                WebviewWindowBuilder::new(app, "full", WebviewUrl::App("full.html".into())).title("Another program").fullscreen(true).build()?;
                return Ok(());
            }
            let h = app.handle().clone();
            let editor = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into())).title("Editor").inner_size(900.0, 600.0);
            let usual = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
            let more = if awake() { " --disable-background-timer-throttling --disable-renderer-backgrounding" } else { "" };
            let editor = editor.additional_browser_args(&format!("{usual}{more}"));
            let editor = if awake() { editor.background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled) } else { editor };
            editor
                .on_new_window(move |url, features| {
                    println!("PROBE asks for a window: {}", url.path());
                    let small = WebviewWindowBuilder::new(&h, "float", WebviewUrl::External("about:blank".parse().unwrap()))
                        .additional_browser_args(&format!("{usual}{more}")).window_features(features).title("Small").decorations(false).always_on_top(true).visible_on_all_workspaces(true).skip_taskbar(true).shadow(false);
                    #[cfg(windows)]
                    let small = small.transparent(true);
                    match small.build() {
                        Ok(window) => NewWindowResponse::Create { window },
                        Err(e) => { println!("PROBE FAILED to make it: {e}"); NewWindowResponse::Deny }
                    }
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the probe");
}
