use crate::settings::SettingsHandle;
use crate::shutdown::Shutdown;
use anyhow::Result;
use log::{debug, info, warn};
use std::sync::mpsc;
use std::thread;
use tokio::sync::mpsc::Receiver;

#[cfg(feature = "tts")]
use prismer::{Backend, BackendId, Error, Features, Prism};

#[allow(clippy::upper_case_acronyms)]
pub(crate) struct TTS {
    settings: SettingsHandle,
    speaker: Option<Speaker>,
}

impl TTS {
    pub fn new(settings: SettingsHandle) -> Result<TTS> {
        Ok(Self {
            settings,
            speaker: None,
        })
    }

    pub async fn listen(&mut self, mut rx: Receiver<String>, mut shutdown: Shutdown) {
        self.warm_up().await;

        loop {
            tokio::select! {
                () = shutdown.recv() => {
                    info!("Shutting down TTS Service");
                    return;
                },
                Some(message) = rx.recv() => {
                    debug!("Received TTS Message: {}", message);
                    self.speak_tts(message).await;
                },
            }
        }
    }

    /// The first thing spoken on macOS is held up while the voice loads. When speech is turned on,
    /// load it as the service starts, by saying something with the volume at nothing.
    async fn warm_up(&mut self) {
        if cfg!(target_os = "macos") && self.settings.get_tts_enabled().await == Some(true) {
            self.send(Request::WarmUp);
        }
    }

    /*
    Ok, so this attempts to send a TTS message, but we shouldn't error out if it fails. Ultimately
    the GoXLR and the Utility will continue to function if this is erroring, and we shouldn't abort
    any normal behaviours because TTS didn't work.
     */
    pub async fn speak_tts(&mut self, message: String) {
        // This is None when the TTS feature isn't in the build.
        if self.settings.get_tts_enabled().await != Some(true) {
            return;
        }
        self.send(Request::Speak(message));
    }

    /// Hands a request to the speech thread, starting it if it isn't running. If it has stopped,
    /// because the backend couldn't be started, the next request starts it again.
    fn send(&mut self, request: Request) {
        if self.speaker.is_none() {
            self.speaker = Speaker::start();
        }
        if let Some(speaker) = &self.speaker
            && speaker.requests.send(request).is_err()
        {
            self.speaker = None;
        }
    }
}

enum Request {
    Speak(String),
    WarmUp,
}

/// The thread which speaks. Prism's objects must stay on the thread which made them, so the
/// thread makes them, and everything to be spoken is handed to it.
struct Speaker {
    requests: mpsc::Sender<Request>,
}

impl Speaker {
    fn start() -> Option<Self> {
        let (requests, received) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("tts".to_string())
            .spawn(move || speak_requests(received));

        match spawned {
            Ok(_) => Some(Self { requests }),
            Err(e) => {
                warn!("Unable to start the TTS thread: {}", e);
                None
            }
        }
    }
}

#[cfg(feature = "tts")]
fn speak_requests(requests: mpsc::Receiver<Request>) {
    let prism = match Prism::new() {
        Ok(prism) => prism,
        Err(e) => {
            warn!("Unable to Spawn TTS instance: {:?}", e);
            return;
        }
    };
    let Some(backend) = open_backend(&prism) else {
        return;
    };
    configure(&prism, &backend);

    while let Ok(request) = requests.recv() {
        match request {
            Request::Speak(message) => {
                if let Err(e) = backend.speak(&message, true) {
                    warn!("Error Sending TTS: {:?}", e);
                }
            }
            Request::WarmUp => warm_up(&backend),
        }
    }
}

#[cfg(not(feature = "tts"))]
fn speak_requests(_requests: mpsc::Receiver<Request>) {
    warn!("TTS Feature is not enabled in build, TTS will not work.");
}

/// Chooses the backend: the one named in GOXLR_TTS_BACKEND, where "best" means the user's screen
/// reader when one is running and a speech engine otherwise. Without it, macOS uses AVSpeech, so
/// that the voice and rate below apply rather than VoiceOver's, and elsewhere the best backend is
/// used, which speaks through the user's screen reader when one is running.
#[cfg(feature = "tts")]
fn open_backend(prism: &Prism) -> Option<Backend<'_>> {
    let wanted = std::env::var("GOXLR_TTS_BACKEND")
        .ok()
        .filter(|name| !name.trim().is_empty());

    let chosen = match wanted.as_deref().map(str::trim) {
        Some(name) if name.eq_ignore_ascii_case("best") => None,
        Some(name) => match prism.backend_id_by_name(name) {
            Ok(id) => Some(id),
            Err(_) => {
                warn!("TTS backend {} not found, using the best available", name);
                None
            }
        },
        None if cfg!(target_os = "macos") => Some(BackendId::AV_SPEECH),
        None => None,
    };

    if let Some(id) = chosen {
        match prism.create(id) {
            Ok(backend) => match backend.initialize() {
                Ok(()) | Err(Error::AlreadyInitialized) => return Some(backend),
                Err(e) => warn!("Unable to start TTS backend {}: {:?}", backend.name(), e),
            },
            Err(e) => warn!("Unable to create TTS backend: {:?}", e),
        }
    }

    match prism.create_best() {
        Ok(backend) => Some(backend),
        Err(e) => {
            warn!("No TTS backend is available: {:?}", e);
            None
        }
    }
}

/// Speech engines speak at full volume. On AVSpeech the rate and voice are chosen too: the maximum
/// rate is unintelligible with current macOS voices, and with no voice chosen macOS speaks with a
/// fallback voice instead of the system voice. Screen readers keep their user's own settings.
#[cfg(feature = "tts")]
fn configure(prism: &Prism, backend: &Backend) {
    info!("TTS backend: {}", backend.name());

    if backend.supports(Features::IS_SPEECH_ENGINE | Features::SET_VOLUME) {
        let _ = backend.set_volume(1.0);
    }

    if prism.backend_name(BackendId::AV_SPEECH).as_deref() != Some(backend.name().as_str()) {
        return;
    }

    // The rate in GOXLR_TTS_RATE when it is set, and a slower default if not.
    let rate = std::env::var("GOXLR_TTS_RATE")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|rate| *rate > 0.0)
        .unwrap_or(0.8)
        .min(1.0);
    let _ = backend.set_rate(rate);

    let (name, language) = wanted_voice();
    let voices = backend.voices().unwrap_or_default();
    let voice = voices.iter().find(|voice| {
        voice.name.eq_ignore_ascii_case(&name)
            && language.as_deref().is_none_or(|wanted| {
                voice
                    .language
                    .as_deref()
                    .is_some_and(|language| language.eq_ignore_ascii_case(wanted))
            })
    });

    match voice {
        Some(voice) => match backend.set_voice(voice.id) {
            Ok(()) => info!(
                "TTS voice: {} ({}), rate: {}",
                voice.name,
                voice.language.as_deref().unwrap_or("no language"),
                rate
            ),
            Err(e) => warn!("Unable to set TTS voice {}: {:?}", name, e),
        },
        None => warn!("TTS voice {} not found, using the default", name),
    }
}

/// The voice in GOXLR_TTS_VOICE, or Reed in US English when it is not set. It can be a name
/// ("Reed"), a name with a language ("Reed (en-US)"), or an Apple voice identifier, as earlier
/// versions took ("com.apple.eloquence.en-US.Reed"), from which the name and language are read.
#[cfg(feature = "tts")]
fn wanted_voice() -> (String, Option<String>) {
    let value = std::env::var("GOXLR_TTS_VOICE")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Reed (en-US)".to_string());
    let value = value.trim();

    if let Some((name, rest)) = value.split_once('(')
        && let Some(language) = rest.trim_end().strip_suffix(')')
    {
        return (name.trim().to_string(), Some(language.trim().to_string()));
    }

    if value.starts_with("com.apple.") {
        let mut parts = value.rsplit('.');
        if let (Some(name), Some(language)) = (parts.next(), parts.next()) {
            let language = language.contains('-').then(|| language.to_string());
            return (name.to_string(), language);
        }
    }

    (value.to_string(), None)
}

/// The first thing spoken is held up while the voice loads, so say something with the volume at
/// nothing. The volume is read as each message is spoken, so it can go straight back afterwards.
#[cfg(feature = "tts")]
fn warm_up(backend: &Backend) {
    if !backend.supports(Features::SET_VOLUME | Features::GET_VOLUME) {
        return;
    }
    if let Ok(volume) = backend.volume()
        && backend.set_volume(0.0).is_ok()
    {
        let _ = backend.speak("ready", true);
        let _ = backend.set_volume(volume);
    }
}

pub async fn spawn_tts_service(settings: SettingsHandle, rx: Receiver<String>, shutdown: Shutdown) {
    info!("Starting TTS Service..");
    let tts = TTS::new(settings);
    if tts.is_err() {
        warn!("Unable to Start TTS Service");
        return;
    }
    tts.unwrap().listen(rx, shutdown).await;
}
