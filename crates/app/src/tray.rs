//! The part of the program that stays while there is no window: an icon and a check for new plays.
//!
//! It is a separate process, so that closing the window really frees the memory, the graphics card
//! and the sound. On Wayland a window cannot hide itself either.

use crate::instance::{self, Message, Role};
use crate::settings::{Reaction, Settings};
use rewind_library::{Folder, Score};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const CHECK_EVERY: Duration = Duration::from_secs(1);

/// Makes sure that the icon is there, or that it is not, depending on the settings.
pub fn follow_settings(settings: &Settings) {
    let message = if settings.stay_in_tray { Message::Reload } else { Message::Quit };
    if !instance::send(Role::Tray, &message)
        && settings.stay_in_tray
        && let Err(e) = instance::spawn(Some("--tray"))
    {
        eprintln!("could not start the tray icon: {e}");
    }
}

pub fn run() {
    let (sender, messages) = channel();
    let quit = Quit::new();
    let (on_message, on_quit) = (sender, quit.clone());
    let listening = instance::listen(Role::Tray, move |message| match message {
        Message::Quit => on_quit.now(),
        message => _ = on_message.send(message),
    });
    if listening.is_err() {
        return;
    }
    let _icon = match icon(quit.clone()) {
        Ok(icon) => icon,
        // Without an icon there would be no way to see or close it.
        Err(e) => return eprintln!("there is no tray icon: {e}"),
    };
    std::thread::spawn(move || watch(messages));
    quit.wait();
}

fn icon(quit: Quit) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let menu = Menu::new();
    let open = MenuItem::with_id("open", "Open rewind", true, None);
    let latest = MenuItem::with_id("latest", "Show the last play", true, None);
    let exit = MenuItem::with_id("quit", "Quit", true, None);
    menu.append_items(&[&open, &latest, &exit])?;
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| match event.id().as_ref() {
        "open" => show(&Message::Front),
        "latest" => show(&Message::Latest),
        "quit" => {
            instance::send(Role::Window, &Message::Quit);
            quit.now();
        }
        _ => {}
    })));
    TrayIconEvent::set_event_handler(Some(|event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            show(&Message::Front);
        }
    }));
    let size = 64;
    Ok(TrayIconBuilder::new()
        .with_id("rewind-rs")
        .with_tooltip("rewind")
        .with_title("rewind")
        .with_icon(Icon::from_rgba(picture(size), size, size)?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?)
}

/// Uses the open window, or opens one.
fn show(message: &Message) {
    if !instance::send(Role::Window, message) {
        let argument = (*message == Message::Latest).then_some("--latest");
        if let Err(e) = instance::spawn(argument) {
            eprintln!("could not open the window: {e}");
        }
    }
}

/// rewind's two arrows, in white.
pub fn picture(size: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // The edges are smoothed by sampling each pixel several times.
            let hits = (0..16).filter(|n| {
                let at = |v: u32, n: u32| (v as f32 + (n as f32 + 0.5) / 4.0) / size as f32;
                let (x, y) = (at(x, n % 4), (at(y, n / 4) - 0.5).abs());
                let arrow = |tip: f32| (tip..tip + 0.42).contains(&x) && y <= (x - tip) * 0.72;
                arrow(0.06) || arrow(0.50)
            });
            pixels.extend([255, 255, 255, (hits.count() * 255 / 16) as u8]);
        }
    }
    pixels
}

/// Waits for new plays while there is no window. When there is one, it takes care of them itself.
fn watch(messages: Receiver<Message>) {
    let mut settings = Settings::load();
    let mut newest = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    'settings: loop {
        settings.add_found_folders(rewind_library::find_folders());
        let folders: Vec<&Folder> = settings.folders.iter().filter(|f| f.enabled).collect();
        let stamp = |folder: &Folder| -> Vec<Option<SystemTime>> {
            let files = folder.open().map(|c| c.watched()).unwrap_or_default();
            files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect()
        };
        let mut seen: Vec<_> = folders.iter().map(|f| stamp(f)).collect();
        loop {
            match messages.recv_timeout(CHECK_EVERY) {
                Ok(Message::Reload) => {
                    settings = Settings::load();
                    continue 'settings;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let mut new: Option<Score> = None;
            for (folder, seen) in folders.iter().zip(&mut seen) {
                let now = stamp(folder);
                if now == *seen {
                    continue;
                }
                *seen = now;
                // The client is not kept, because what it reads takes a lot of memory.
                let scores = folder.open().and_then(|c| c.scores()).unwrap_or_default();
                let latest = scores.into_iter().filter(|s| s.date > newest).max_by_key(|s| s.date);
                new = new.into_iter().chain(latest).max_by_key(|s| s.date);
                release_memory();
            }
            let Some(score) = new else { continue };
            newest = score.date;
            let reaction = if score.failed { settings.after_failing } else { settings.after_finishing };
            if reaction == Reaction::Show && !instance::send(Role::Window, &Message::Ping) {
                show(&Message::Latest);
            }
        }
    }
}

/// The allocator keeps freed memory for later, but the next play may be hours away.
fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: it can be called at any time from any thread.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Ends the main thread from any other one.
#[cfg(not(windows))]
#[derive(Clone)]
struct Quit(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

#[cfg(not(windows))]
impl Quit {
    fn new() -> Quit {
        Quit(Default::default())
    }

    fn now(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }

    fn wait(&self) {
        let quit = self.0.0.lock().unwrap();
        drop(self.0.1.wait_while(quit, |quit| !*quit).unwrap());
    }
}

/// On Windows the icon only works while its thread handles the messages of the system.
#[cfg(windows)]
#[derive(Clone)]
struct Quit(u32);

#[cfg(windows)]
impl Quit {
    /// It has to be made in the main thread.
    fn new() -> Quit {
        // SAFETY: it has no requirements.
        Quit(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() })
    }

    fn now(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        // SAFETY: the main thread lasts as long as the process, and the message has no pointers.
        unsafe { PostThreadMessageW(self.0, WM_QUIT, 0, 0) };
    }

    fn wait(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage};
        // SAFETY: a zeroed message is valid, and it is only read after the system fills it.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
