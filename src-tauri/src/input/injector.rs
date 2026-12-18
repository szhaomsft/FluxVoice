use enigo::{Enigo, Key, Keyboard, Settings};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

#[cfg(target_os = "windows")]
use clipboard_win::{formats, get_clipboard, set_clipboard};

// Commands to send to the injector thread
enum InjectorCommand {
    InjectText(String, bool, oneshot::Sender<Result<Instant, String>>),
}

pub struct TextInjector {
    command_sender: mpsc::Sender<InjectorCommand>,
}

// Safe because we communicate via channels
unsafe impl Send for TextInjector {}
unsafe impl Sync for TextInjector {}

impl TextInjector {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<InjectorCommand>();

        // Spawn a dedicated thread for text injection
        thread::spawn(move || {
            let settings = Settings::default();
            let mut enigo = match Enigo::new(&settings) {
                Ok(e) => e,
                Err(e) => {
                    log::error!("Failed to create Enigo instance: {}", e);
                    return;
                }
            };

            loop {
                match rx.recv() {
                    Ok(InjectorCommand::InjectText(text, immediate, response_tx)) => {
                        let result = inject_text_impl(&mut enigo, &text, immediate);
                        let _ = response_tx.send(result);
                    }
                    Err(_) => {
                        // Channel closed, exit thread
                        break;
                    }
                }
            }
        });

        Self { command_sender: tx }
    }

    pub async fn inject_text(&mut self, text: &str, immediate: bool) -> Result<Instant, String> {
        let (response_tx, response_rx) = oneshot::channel();
        self.command_sender
            .send(InjectorCommand::InjectText(text.to_string(), immediate, response_tx))
            .map_err(|e| format!("Failed to send inject command: {}", e))?;

        response_rx
            .await
            .map_err(|e| format!("Failed to receive inject response: {}", e))?
    }
}

fn inject_text_impl(enigo: &mut Enigo, text: &str, immediate: bool) -> Result<Instant, String> {
    if !immediate {
        thread::sleep(Duration::from_millis(100));
    }

    // Save original clipboard content
    let original_clipboard = get_clipboard_text();

    // Use clipboard approach for better reliability
    copy_to_clipboard(text)?;

    // Simulate paste: Ctrl+V on Windows, Cmd+V on macOS
    #[cfg(target_os = "macos")]
    let modifier = Key::Meta;
    #[cfg(not(target_os = "macos"))]
    let modifier = Key::Control;

    enigo
        .key(modifier, enigo::Direction::Press)
        .map_err(|e| format!("Failed to press modifier: {}", e))?;
    if !immediate {
        thread::sleep(Duration::from_millis(50));
    }
    enigo
        .key(Key::Unicode('v'), enigo::Direction::Click)
        .map_err(|e| format!("Failed to press V: {}", e))?;
    let dispatched = Instant::now();
    thread::sleep(Duration::from_millis(50));
    enigo
        .key(modifier, enigo::Direction::Release)
        .map_err(|e| format!("Failed to release modifier: {}", e))?;

    // Wait for paste to complete, then restore original clipboard
    thread::sleep(Duration::from_millis(100));
    if let Some(original) = original_clipboard {
        if let Err(e) = copy_to_clipboard(&original) {
            log::warn!("Failed to restore clipboard: {}", e);
        }
    }

    println!("[latency] paste_to_clipboard_cleanup_ms={}", dispatched.elapsed().as_millis());
    Ok(dispatched)
}

#[cfg(target_os = "windows")]
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    set_clipboard(formats::Unicode, text).map_err(|e| format!("Clipboard error: {}", e))
}

#[cfg(target_os = "windows")]
fn get_clipboard_text() -> Option<String> {
    get_clipboard::<String, _>(formats::Unicode).ok()
}

#[cfg(target_os = "macos")]
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {}", e))?;
    clipboard.set_text(text).map_err(|e| format!("Clipboard error: {}", e))
}

#[cfg(target_os = "macos")]
fn get_clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn copy_to_clipboard(_text: &str) -> Result<(), String> {
    Err("Clipboard operation not supported on this platform".to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn get_clipboard_text() -> Option<String> {
    None
}
