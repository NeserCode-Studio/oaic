use std::{
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

use serde::{Deserialize, Serialize};

use crate::{
    diagnostics::logging::{LogLevel, LogRecord, RuntimeLogger},
    domain::{model::QualityLevel, AppError},
    playback::PlaybackEngine,
    storage::GlobalShortcutStore,
};

#[cfg(windows)]
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN,
        },
        WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY},
    },
};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GlobalShortcutSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub play_pause: Option<String>,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalShortcutAction {
    PlayPause,
    Next,
    Previous,
}

impl GlobalShortcutAction {
    fn id(self) -> i32 {
        match self {
            Self::PlayPause => 1,
            Self::Next => 2,
            Self::Previous => 3,
        }
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hotkey {
    modifiers: u32,
    vk: u16,
}

#[cfg(windows)]
struct HotkeyWorker {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

pub struct GlobalShortcutService {
    store: GlobalShortcutStore,
    controller: GlobalHotkeyController,
    engine: Arc<PlaybackEngine>,
    settings: Mutex<GlobalShortcutSettings>,
}

impl GlobalShortcutService {
    pub fn new(
        store: GlobalShortcutStore,
        engine: Arc<PlaybackEngine>,
        logger: Arc<RuntimeLogger>,
    ) -> Result<Self, AppError> {
        let controller = GlobalHotkeyController::new(Arc::clone(&logger));
        let mut settings = match store.load() {
            Ok(value) => value,
            Err(error) => {
                log_shortcut_warning(
                    &logger,
                    "saved global shortcuts could not be loaded",
                    &error,
                );
                GlobalShortcutSettings::default()
            }
        };
        if let Err(error) = controller.apply(&settings, &engine) {
            log_shortcut_warning(
                &logger,
                "saved global shortcuts could not be registered",
                &error,
            );
            settings = GlobalShortcutSettings::default();
            let _ = store.save(&settings);
        }
        Ok(Self {
            store,
            controller,
            engine,
            settings: Mutex::new(settings),
        })
    }

    pub fn settings(&self) -> GlobalShortcutSettings {
        self.settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn update(
        &self,
        settings: GlobalShortcutSettings,
    ) -> Result<GlobalShortcutSettings, AppError> {
        validate_shortcuts(&settings)?;
        let previous = self.settings();
        if let Err(error) = self.controller.apply(&settings, &self.engine) {
            let _ = self.controller.apply(&previous, &self.engine);
            return Err(error);
        }
        if let Err(error) = self.store.save(&settings) {
            let _ = self.controller.apply(&previous, &self.engine);
            return Err(error);
        }
        *self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = settings.clone();
        Ok(settings)
    }
}

fn log_shortcut_warning(logger: &Arc<RuntimeLogger>, message: &str, error: &AppError) {
    let _ = logger.record(LogRecord::new(
        LogLevel::Warn,
        "system.shortcuts",
        format!("{message}: {}", error.code),
    ));
}

fn validate_shortcuts(settings: &GlobalShortcutSettings) -> Result<(), AppError> {
    let values = [
        settings.play_pause.as_deref(),
        settings.next.as_deref(),
        settings.previous.as_deref(),
    ];
    let mut seen = std::collections::HashSet::new();
    for value in values.into_iter().flatten() {
        if !seen.insert(value) {
            return Err(AppError::invalid_input("global shortcuts must be unique"));
        }
    }
    Ok(())
}

#[cfg(windows)]
pub struct GlobalHotkeyController {
    worker: Mutex<Option<HotkeyWorker>>,
    logger: Arc<RuntimeLogger>,
}

#[cfg(windows)]
impl GlobalHotkeyController {
    pub fn new(logger: Arc<RuntimeLogger>) -> Self {
        Self {
            worker: Mutex::new(None),
            logger,
        }
    }

    pub fn apply(
        &self,
        settings: &GlobalShortcutSettings,
        engine: &Arc<PlaybackEngine>,
    ) -> Result<(), AppError> {
        let mut worker = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(current) = worker.take() {
            stop_worker(current);
        }
        if !settings.enabled {
            return Ok(());
        }

        let hotkeys = shortcuts(settings)?;
        if hotkeys.is_empty() {
            return Ok(());
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let engine = Arc::clone(engine);
        let logger = Arc::clone(&self.logger);
        let join = thread::spawn(move || {
            let thread_id = unsafe { GetCurrentThreadId() };
            let mut registered = Vec::new();
            let mut registration_error = None;
            for (id, hotkey) in hotkeys {
                let result = unsafe {
                    RegisterHotKey(std::ptr::null_mut(), id, hotkey.modifiers, hotkey.vk as u32)
                };
                if result == 0 {
                    registration_error = Some(AppError::invalid_input(
                        "the global shortcut is unavailable",
                    ));
                    break;
                }
                registered.push(id);
            }
            let _ = sender.send((thread_id, registration_error.is_some()));
            if registration_error.is_none() {
                run_message_loop(&registered, engine, logger);
            }
            for id in registered {
                unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
            }
        });

        let (thread_id, failed) = receiver
            .recv()
            .map_err(|_| AppError::internal("global shortcut worker stopped"))?;
        if failed {
            let _ = join.join();
            return Err(AppError::invalid_input(
                "the global shortcut could not be registered",
            ));
        }
        *worker = Some(HotkeyWorker {
            thread_id,
            join: Some(join),
        });
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for GlobalHotkeyController {
    fn drop(&mut self) {
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            stop_worker(worker);
        }
    }
}

#[cfg(windows)]
fn stop_worker(worker: HotkeyWorker) {
    unsafe {
        PostThreadMessageW(worker.thread_id, WM_APP + 1, 0, 0);
    }
    if let Some(join) = worker.join {
        let _ = join.join();
    }
}

#[cfg(windows)]
fn run_message_loop(registered: &[i32], engine: Arc<PlaybackEngine>, logger: Arc<RuntimeLogger>) {
    loop {
        let mut message = MSG::default();
        let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        if message.message == WM_APP + 1 {
            break;
        }
        if message.message == WM_HOTKEY {
            let id = message.wParam as i32;
            if registered.contains(&id) {
                execute_action(id, &engine, &logger);
            }
        }
    }
}

#[cfg(windows)]
fn execute_action(id: i32, engine: &Arc<PlaybackEngine>, logger: &Arc<RuntimeLogger>) {
    let result = match id {
        1 => {
            let state = engine.snapshot().state;
            if state == crate::domain::events::PlaybackState::Playing {
                engine.pause().map(|_| ())
            } else {
                engine.resume().map(|_| ())
            }
        }
        2 => engine.next(QualityLevel::Lossless).map(|_| ()),
        3 => engine.previous(QualityLevel::Lossless).map(|_| ()),
        _ => Ok(()),
    };
    if let Err(error) = result {
        let _ = logger.record(LogRecord::new(
            LogLevel::Warn,
            "system.shortcuts",
            format!("global shortcut action failed: {}", error.code),
        ));
    }
}

#[cfg(windows)]
fn shortcuts(settings: &GlobalShortcutSettings) -> Result<Vec<(i32, Hotkey)>, AppError> {
    let mut result = Vec::new();
    if let Some(value) = settings.play_pause.as_deref() {
        result.push((GlobalShortcutAction::PlayPause.id(), parse_hotkey(value)?));
    }
    if let Some(value) = settings.next.as_deref() {
        result.push((GlobalShortcutAction::Next.id(), parse_hotkey(value)?));
    }
    if let Some(value) = settings.previous.as_deref() {
        result.push((GlobalShortcutAction::Previous.id(), parse_hotkey(value)?));
    }
    Ok(result)
}

#[cfg(windows)]
fn parse_hotkey(value: &str) -> Result<Hotkey, AppError> {
    let mut modifiers = 0;
    let mut key = None;
    for part in value.split('+') {
        match part.trim() {
            "Ctrl" => modifiers |= MOD_CONTROL,
            "Shift" => modifiers |= MOD_SHIFT,
            "Alt" => modifiers |= MOD_ALT,
            "Win" | "Meta" | "Cmd" => modifiers |= MOD_WIN,
            other => key = Some(other),
        }
    }
    let key = key.ok_or_else(|| AppError::invalid_input("a global shortcut needs a key"))?;
    let vk = virtual_key(key)
        .ok_or_else(|| AppError::invalid_input("the global shortcut key is unsupported"))?;
    Ok(Hotkey { modifiers, vk })
}

#[cfg(windows)]
fn virtual_key(key: &str) -> Option<u16> {
    if key.len() == 1 {
        let character = key.chars().next()?.to_ascii_uppercase();
        if character.is_ascii_alphanumeric() {
            return Some(character as u16);
        }
        return None;
    }
    Some(match key {
        "Space" => 0x20,
        "Tab" => 0x09,
        "Up" => 0x26,
        "Down" => 0x28,
        "Left" => 0x25,
        "Right" => 0x27,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Semicolon" => 0xBA,
        "Quote" => 0xDE,
        "BracketLeft" => 0xDB,
        "BracketRight" => 0xDD,
        "Minus" => 0xBD,
        "Equal" => 0xBB,
        "Backslash" => 0xDC,
        "Backquote" => 0xC0,
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        _ => return None,
    })
}

#[cfg(not(windows))]
pub struct GlobalHotkeyController;

#[cfg(not(windows))]
impl GlobalHotkeyController {
    pub fn new(_logger: Arc<RuntimeLogger>) -> Self {
        Self
    }

    pub fn apply(
        &self,
        _settings: &GlobalShortcutSettings,
        _engine: &Arc<PlaybackEngine>,
    ) -> Result<(), AppError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_settings_default_to_disabled() {
        let settings = GlobalShortcutSettings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.play_pause, None);
    }

    #[test]
    fn duplicate_shortcuts_are_rejected() {
        let settings = GlobalShortcutSettings {
            enabled: true,
            play_pause: Some("Ctrl+Alt+P".to_string()),
            next: Some("Ctrl+Alt+P".to_string()),
            previous: None,
        };
        assert!(validate_shortcuts(&settings).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn hotkeys_parse_supported_combinations() {
        let hotkey = parse_hotkey("Ctrl+Alt+P").expect("hotkey");
        assert_eq!(hotkey.modifiers, MOD_CONTROL | MOD_ALT);
        assert_eq!(hotkey.vk, b'P' as u16);
    }

    #[cfg(windows)]
    #[test]
    fn hotkeys_reject_missing_keys() {
        assert!(parse_hotkey("Ctrl+Alt").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn hotkeys_validate_keys_without_registering_with_windows() {
        let space = parse_hotkey("Win+Space").expect("Windows and Space");
        assert_eq!(space.modifiers, MOD_WIN);
        assert_eq!(space.vk, 0x20);
        assert!(parse_hotkey("Ctrl+UnsupportedKey").is_err());
        assert!(parse_hotkey("").is_err());
    }
}
