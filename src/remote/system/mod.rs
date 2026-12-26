//! Controls whatever app is on screen, which telka itself may not do: Android lets no app press
//! keys in another. The TV's own "Android TV Remote Service" can. Phones use it over the network;
//! telka connects to it from the TV itself and passes on what its paired phones send. Some
//! services let the TV itself pair but not send commands. Those go through a relay in the network,
//! which sees only TLS.
//!
//! The service wants to be paired once, with a code that it shows on the TV. It then knows telka
//! by its TLS certificate, and telka knows the service by its key. TLS is behind [`Connector`],
//! because Android has it built in; the protocol runs in tests on a desktop.
//!
//! The connection exists only while a phone uses the page. Some TVs offer "use the keyboard on
//! your phone" instead of their own for as long as a remote is connected, and that should not
//! bother those who have only the plain remote in their hand.

#[cfg(target_os = "android")]
mod android;
#[cfg(test)]
pub mod tests;
mod wire;

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(target_os = "android")]
pub use android::AndroidConnector;
use wire::{Direction, Frames, PairingAnswer, RemoteEvent, TextField};

use super::{lock, spawn};
use crate::catalog::save;
use crate::config::Relay;

const COMMAND_PORT: u16 = 6466;
const PAIRING_PORT: u16 = 6467;
/// The connection stays for this long after the last sign of a phone.
const LINGER: Duration = Duration::from_secs(60);
/// How long a key waits for the connection, if there is none.
pub const PATIENCE: Duration = Duration::from_secs(3);
const FIRST_DELAY: Duration = Duration::from_millis(250);
const LONGEST_DELAY: Duration = Duration::from_secs(30);
/// For typing the code.
const PAIRING_LIFETIME: Duration = Duration::from_secs(180);
/// A held button is released after this, if the phone never does it.
const LONGEST_HOLD: Duration = Duration::from_secs(10);
/// The power key toggles. A second one soon after the first would turn the TV back on.
const POWER_PAUSE: Duration = Duration::from_secs(5);
/// Keys and inserted text take different ways through Android, so one could overtake the other.
const SETTLE: Duration = Duration::from_millis(60);
const MAX_DELETE: usize = 200;
const MAX_TEXT: usize = 2000;

/// Android's key codes.
pub mod key {
    pub const HOME: u32 = 3;
    pub const BACK: u32 = 4;
    pub const UP: u32 = 19;
    pub const DOWN: u32 = 20;
    pub const LEFT: u32 = 21;
    pub const RIGHT: u32 = 22;
    pub const CENTER: u32 = 23;
    pub const VOLUME_UP: u32 = 24;
    pub const VOLUME_DOWN: u32 = 25;
    pub const POWER: u32 = 26;
    pub const ENTER: u32 = 66;
    pub const DELETE: u32 = 67;
    pub const PLAY_PAUSE: u32 = 85;
    pub const STOP: u32 = 86;
    pub const NEXT: u32 = 87;
    pub const PREVIOUS: u32 = 88;
    pub const REWIND: u32 = 89;
    pub const FORWARD: u32 = 90;
    pub const PLAY: u32 = 126;
    pub const PAUSE: u32 = 127;
    pub const VOLUME_MUTE: u32 = 164;
}

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing answers, or it stopped.
    Lost(String),
    /// Something answers, but one side does not trust the other.
    Refused(String),
    /// The relay in the network cannot be reached, so nothing is known about the service.
    NoRelay { relay: String, error: String },
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Lost(error) | Self::Refused(error) => f.write_str(error),
            Self::NoRelay { relay, error } => write!(f, "the relay {relay}: {error}"),
        }
    }
}

/// Which service to talk to.
#[derive(Debug, Clone, Copy)]
pub enum Trust<'a> {
    /// Any. The pairing secret then proves that both sides saw the right keys.
    Pairing,
    /// Only the one with this public key.
    Pinned(&'a [u8]),
}

/// An encrypted connection. Reading and writing happen on different threads.
pub trait Link: Send + Sync {
    /// Waits for more bytes. There are none when the connection has ended.
    fn read(&self) -> Result<Vec<u8>, Failure>;
    fn write(&self, bytes: &[u8]) -> Result<(), Failure>;
    /// Also ends a `read` that waits.
    fn close(&self);
    /// Modulus and exponent of telka's own certificate, one after the other.
    fn client_key(&self) -> Result<Vec<u8>, Failure>;
    /// The same for the service's certificate.
    fn server_key(&self) -> Result<Vec<u8>, Failure>;
    /// The service's public key, for [`Trust::Pinned`].
    fn server_pin(&self) -> Result<Vec<u8>, Failure>;
}

/// Where to look for the service's `port`, in this order. Pairing never leaves the TV, because it
/// trusts whoever answers. Commands go only through the relay, if there is one.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn targets(
    port: u16,
    trust: Trust<'_>,
    relay: Option<&Relay>,
    own_address: Option<IpAddr>,
) -> Vec<(String, u16)> {
    match (trust, relay) {
        (Trust::Pinned(_), Some(relay)) => vec![(relay.host.clone(), relay.port)],
        // The service may listen only on the address in the home network.
        _ => [Some(Ipv4Addr::LOCALHOST.into()), own_address]
            .into_iter()
            .flatten()
            .map(|ip| (ip.to_string(), port))
            .collect(),
    }
}

pub trait Connector: Send + Sync + 'static {
    /// Connects to a port of this TV's service, and must fail if the service is not the one to trust.
    /// `read` gives up after `silence`.
    fn connect(
        &self,
        port: u16,
        silence: Duration,
        trust: Trust<'_>,
    ) -> Result<Arc<dyn Link>, Failure>;
}

/// What is kept about the pairing. telka's certificate is kept by the [`Connector`].
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct Record {
    /// The service's public key in hexadecimal digits. Another app that took its port must not
    /// get what is typed.
    server: Option<String>,
}

impl Record {
    fn pin(&self) -> Option<Vec<u8>> {
        let digits = self.server.as_deref().filter(|digits| !digits.is_empty())?;
        let pairs = digits.as_bytes().chunks(2);
        pairs
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Unpaired,
    Connecting,
    Ready,
    Unavailable,
    /// Paired once, but one side does not trust the other any more.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub level: u64,
    pub max: u64,
    pub muted: bool,
}

struct Inner {
    /// `None` until paired.
    pin: Option<Vec<u8>>,
    status: Status,
    /// The relay's address, if the last attempt did not even reach that.
    missing_relay: Option<String>,
    /// Only once the service has accepted telka.
    link: Option<Arc<dyn Link>>,
    on: Option<bool>,
    app: String,
    volume: Option<Volume>,
    /// From the service, to be sent back with text. Zero while no field has the focus.
    counter: u64,
    field: TextField,
    wanted_until: Option<Instant>,
    /// Skips the delay before the next attempt.
    hurry: bool,
    working: bool,
    held: Option<(u32, Instant)>,
    /// When, and whether to turn the TV on. Until the service reports that state.
    power_pressed: Option<(Instant, bool)>,
}

impl Inner {
    fn wanted(&self) -> bool {
        self.wanted_until.is_some_and(|end| Instant::now() < end)
    }
}

struct Pairing {
    link: Arc<dyn Link>,
    frames: Frames,
    started: Instant,
}

impl Drop for Pairing {
    fn drop(&mut self) {
        // The TV then takes the code off the screen.
        self.link.close();
    }
}

pub struct SystemRemote {
    connector: Box<dyn Connector>,
    file: PathBuf,
    /// Tells the phones that the state may be different.
    changed: Box<dyn Fn() + Send + Sync>,
    inner: Mutex<Inner>,
    /// Something in `inner` changed that a thread may wait for.
    wake: Condvar,
    /// Held for as long as a step of the pairing takes.
    pairing: Mutex<Option<Pairing>>,
}

impl SystemRemote {
    pub fn new(
        connector: Box<dyn Connector>,
        file: PathBuf,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let pin = toml::from_str::<Record>(&text).unwrap_or_default().pin();
        Arc::new(Self {
            connector,
            file,
            changed: Box::new(changed),
            inner: Mutex::new(Inner {
                status: match pin {
                    Some(_) => Status::Connecting,
                    None => Status::Unpaired,
                },
                pin,
                missing_relay: None,
                link: None,
                on: None,
                app: String::new(),
                volume: None,
                counter: 0,
                field: TextField::default(),
                wanted_until: None,
                hurry: false,
                working: false,
                held: None,
                power_pressed: None,
            }),
            wake: Condvar::new(),
            pairing: Mutex::new(None),
        })
    }

    /// For the page.
    pub fn state(&self) -> Value {
        let inner = lock(&self.inner);
        let status = match inner.status {
            Status::Unpaired => "unpaired",
            Status::Connecting => "connecting",
            Status::Ready => "ready",
            Status::Unavailable => "unavailable",
            Status::Refused => "refused",
        };
        // What is in the field stays on the TV: it may be a password.
        let field = (inner.field.counter != 0).then(|| json!({ "label": inner.field.label }));
        json!({
            "status": status,
            "missing_relay": inner.missing_relay,
            "app": inner.app,
            "field": field,
        })
    }

    pub fn is_ready(&self) -> bool {
        lock(&self.inner).link.is_some()
    }

    pub fn volume(&self) -> Option<Volume> {
        lock(&self.inner).volume.filter(|volume| volume.max > 0)
    }

    /// A phone is there. Connects, if telka is paired.
    pub fn touch(self: &Arc<Self>) {
        let mut inner = lock(&self.inner);
        if !inner.wanted() {
            inner.hurry = true;
        }
        inner.wanted_until = Some(Instant::now() + LINGER);
        if inner.pin.is_some() && !inner.working {
            let remote = self.clone();
            match spawn("system-remote", move || remote.work()) {
                Ok(()) => inner.working = true,
                Err(error) => eprintln!("telka: {error}"),
            }
        }
        self.wake.notify_all();
    }

    /// The TV woke up, so the service may answer again. Without a phone this does nothing.
    pub fn hurry(&self) {
        lock(&self.inner).hurry = true;
        self.wake.notify_all();
    }

    // Commands

    /// The connection, waiting a moment for it if need be.
    fn ready(self: &Arc<Self>) -> Result<Arc<dyn Link>, String> {
        self.ready_within(PATIENCE)
    }

    fn ready_within(self: &Arc<Self>, patience: Duration) -> Result<Arc<dyn Link>, String> {
        self.touch();
        let deadline = Instant::now() + patience;
        let mut inner = lock(&self.inner);
        if inner.link.is_none() {
            inner.hurry = true;
            self.wake.notify_all();
        }
        loop {
            if let Some(link) = &inner.link {
                return Ok(link.clone());
            }
            match inner.status {
                Status::Unpaired => {
                    return Err("This needs the TV's own remote service. Set up “Control other apps” first.".into());
                }
                Status::Refused => {
                    return Err(
                        "The TV and telka no longer trust each other. Connect them again.".into(),
                    );
                }
                _ => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(match &inner.missing_relay {
                    Some(relay) => no_relay(relay),
                    None => NO_ANSWER.into(),
                });
            }
            let woken = self.wake.wait_timeout(inner, left);
            inner = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn write(link: &Arc<dyn Link>, message: &[u8]) -> Result<(), String> {
        link.write(message).map_err(|_| {
            // Ends the read as well, and with it the session.
            link.close();
            "The connection to the TV's remote service broke. Try again.".into()
        })
    }

    /// Presses and releases a key.
    pub fn press(self: &Arc<Self>, code: u32) -> Result<(), String> {
        let link = self.ready()?;
        Self::write(&link, &wire::key(code, Direction::Short))
    }

    /// Presses a key until [`Self::release`].
    pub fn hold(self: &Arc<Self>, code: u32) -> Result<(), String> {
        let link = self.ready()?;
        self.release()?;
        let now = Instant::now();
        lock(&self.inner).held = Some((code, now));
        Self::write(&link, &wire::key(code, Direction::Start))?;
        // The phone may lose its connection with the finger on the button.
        let remote = self.clone();
        spawn("system-remote-hold", move || {
            thread::sleep(LONGEST_HOLD);
            let still_held = lock(&remote.inner).held == Some((code, now));
            if still_held {
                let _ = remote.release();
            }
        })
    }

    pub fn release(&self) -> Result<(), String> {
        let (held, link) = {
            let mut inner = lock(&self.inner);
            (inner.held.take(), inner.link.clone())
        };
        match (held, link) {
            (Some((code, _)), Some(link)) => Self::write(&link, &wire::key(code, Direction::End)),
            _ => Ok(()),
        }
    }

    /// Edits the field that has the focus: deletes before the cursor, inserts there, then
    /// presses Enter.
    pub fn edit(self: &Arc<Self>, delete: usize, text: &str, enter: bool) -> Result<(), String> {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if delete > MAX_DELETE || text.chars().count() > MAX_TEXT {
            return Err("That is too much text at once.".into());
        }
        let link = self.ready()?;
        for _ in 0..delete {
            Self::write(&link, &wire::key(key::DELETE, Direction::Short))?;
        }
        if !text.is_empty() {
            if delete > 0 {
                thread::sleep(SETTLE);
            }
            let (counter, field) = {
                let inner = lock(&self.inner);
                (inner.counter, inner.field.counter)
            };
            Self::write(&link, &wire::insert(counter, field, &text))?;
        }
        if enter {
            if delete > 0 || !text.is_empty() {
                thread::sleep(SETTLE);
            }
            Self::write(&link, &wire::key(key::ENTER, Direction::Short))?;
        }
        Ok(())
    }

    /// Presses the power key, which toggles, if the service says that the TV is not yet as wanted.
    /// Returns whether it was pressed.
    pub fn press_power(self: &Arc<Self>, on: bool, patience: Duration) -> Result<bool, String> {
        let link = self.ready_within(patience)?;
        {
            let mut inner = lock(&self.inner);
            // The service reports the state before the link is there to be used.
            let pressed = inner.power_pressed;
            if inner.on != Some(!on) || pressed.is_some_and(|(at, _)| at.elapsed() < POWER_PAUSE) {
                return Ok(false);
            }
            inner.power_pressed = Some((Instant::now(), on));
        }
        Self::write(&link, &wire::key(key::POWER, Direction::Short))?;
        Ok(true)
    }

    // Pairing

    /// Makes the TV show a code. Returns once it is on the screen, with the time it stays there.
    pub fn start_pairing(self: &Arc<Self>) -> Result<Duration, String> {
        let mut pairing = lock(&self.pairing);
        // Takes the old code off the screen first.
        *pairing = None;
        let link = self
            .connector
            .connect(PAIRING_PORT, Duration::from_secs(10), Trust::Pairing)
            .map_err(|failure| explain(&failure))?;
        let started = Instant::now();
        let mut new = Pairing {
            link,
            frames: Frames::default(),
            started,
        };
        let mut message = wire::pairing_request("telka");
        loop {
            new.link.write(&message).map_err(|f| explain(&f))?;
            message = match new.answer()? {
                PairingAnswer::RequestAccepted => wire::pairing_options(),
                PairingAnswer::Options => wire::pairing_configuration(),
                PairingAnswer::Configured => break,
                other => {
                    eprintln!("telka: the remote service answered {other:?} to pairing");
                    return Err("The TV refused to show a code. Try again.".into());
                }
            };
        }
        *pairing = Some(new);
        let remote = self.clone();
        spawn("system-remote-code", move || {
            thread::sleep(PAIRING_LIFETIME);
            let mut pairing = lock(&remote.pairing);
            if pairing.as_ref().is_some_and(|p| p.started == started) {
                *pairing = None;
            }
        })?;
        Ok(PAIRING_LIFETIME)
    }

    pub fn cancel_pairing(&self) {
        *lock(&self.pairing) = None;
    }

    /// `code` is what the TV shows. After a typing error, it can be tried again.
    pub fn finish_pairing(self: &Arc<Self>, code: &str) -> Result<(), String> {
        let mut pairing = lock(&self.pairing);
        let current = pairing
            .as_mut()
            .ok_or("That code has expired. Get a new one.")?;
        let link = current.link.clone();
        let client = link.client_key().map_err(|f| explain(&f))?;
        let server = link.server_key().map_err(|f| explain(&f))?;
        let pin = link.server_pin().map_err(|f| explain(&f))?;
        let secret = wire::secret(&client, &server, code.trim())
            .ok_or("Wrong code. Check the TV and try again.")?;
        let sent = link.write(&wire::pairing_secret(&secret));
        let answer = match sent {
            Ok(()) => current.answer(),
            Err(failure) => Err(explain(&failure)),
        };
        // Whatever the answer is, this code has been used.
        *pairing = None;
        match answer {
            Ok(PairingAnswer::SecretAccepted) => {}
            Ok(PairingAnswer::BadSecret) => {
                return Err("The TV did not accept the code. Get a new one.".into());
            }
            Ok(_) | Err(_) => return Err("The TV has closed the code. Get a new one.".into()),
        }
        let digits = pin.iter().map(|byte| format!("{byte:02x}")).collect();
        let record = Record {
            server: Some(digits),
        };
        save(&self.file, &record)?;
        let old = {
            let mut inner = lock(&self.inner);
            inner.pin = Some(pin);
            inner.status = Status::Connecting;
            inner.hurry = true;
            inner.link.take()
        };
        if let Some(old) = old {
            old.close();
        }
        self.touch();
        (self.changed)();
        Ok(())
    }

    // The connection

    /// Keeps the connection for as long as a phone needs it. Sleeps without one.
    fn work(self: &Arc<Self>) {
        let mut delay = FIRST_DELAY;
        loop {
            let pin = {
                let mut inner = lock(&self.inner);
                while !inner.wanted() {
                    let woken = self.wake.wait(inner);
                    inner = woken.unwrap_or_else(PoisonError::into_inner);
                }
                inner.hurry = false;
                inner.pin.clone().unwrap_or_default()
            };
            let result = self.session(&pin);
            if let Err(error) = &result {
                eprintln!("telka: no connection to the remote service: {error}");
            }
            {
                let mut inner = lock(&self.inner);
                let was_ready = inner.link.take().is_some();
                inner.held = None;
                inner.volume = None;
                inner.app.clear();
                inner.counter = 0;
                inner.field = TextField::default();
                inner.on = None;
                inner.missing_relay = match &result {
                    Err(Failure::NoRelay { relay, .. }) => Some(relay.clone()),
                    _ => None,
                };
                let failed_again = !was_ready && delay > FIRST_DELAY;
                if inner.pin.as_ref() != Some(&pin) {
                    // Paired again meanwhile.
                    inner.hurry = true;
                }
                (inner.status, delay) = match &result {
                    _ if inner.hurry => (Status::Connecting, FIRST_DELAY),
                    Err(Failure::Refused(_)) => (Status::Refused, LONGEST_DELAY),
                    Err(Failure::Lost(_) | Failure::NoRelay { .. }) if failed_again => {
                        (Status::Unavailable, delay)
                    }
                    _ if was_ready => (Status::Connecting, FIRST_DELAY),
                    _ => (Status::Connecting, delay),
                };
            }
            self.wake.notify_all();
            (self.changed)();
            let until = Instant::now() + delay;
            delay = (delay * 2).min(LONGEST_DELAY);
            let mut inner = lock(&self.inner);
            while !inner.hurry {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let woken = self.wake.wait_timeout(inner, left);
                inner = woken.unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }

    /// One connection, until it ends or no phone has been there for a while.
    fn session(self: &Arc<Self>, pin: &[u8]) -> Result<(), Failure> {
        // The service sends a ping every five seconds.
        let silence = Duration::from_secs(16);
        let trust = Trust::Pinned(pin);
        let link = self.connector.connect(COMMAND_PORT, silence, trust)?;
        let result = self.converse(&link);
        link.close();
        result
    }

    fn converse(&self, link: &Arc<dyn Link>) -> Result<(), Failure> {
        let mut frames = Frames::default();
        let mut features = wire::feature::WANTED;
        loop {
            let data = link.read()?;
            if data.is_empty() {
                return Err(Failure::Lost("the service closed the connection".into()));
            }
            frames.push(&data);
            while let Some(message) = frames.next().map_err(malformed)? {
                match RemoteEvent::parse(&message).map_err(malformed)? {
                    RemoteEvent::Configure(offered) => {
                        features &= offered;
                        link.write(&wire::configure(features))?;
                    }
                    RemoteEvent::SetActive => link.write(&wire::set_active(features))?,
                    RemoteEvent::Ping(value) => link.write(&wire::pong(value))?,
                    RemoteEvent::Error => eprintln!("telka: the remote service reports an error"),
                    RemoteEvent::Other => {}
                    event => self.note(link, event),
                }
            }
            if !lock(&self.inner).wanted() {
                return Ok(());
            }
        }
    }

    fn note(&self, link: &Arc<dyn Link>, event: RemoteEvent) {
        let mut inner = lock(&self.inner);
        match event {
            RemoteEvent::Power(on) => {
                inner.on = Some(on);
                if inner.power_pressed.is_some_and(|(_, wanted)| wanted == on) {
                    inner.power_pressed = None;
                }
                // The service sends this last when it accepts a connection.
                if inner.link.is_none() {
                    inner.link = Some(link.clone());
                    inner.status = Status::Ready;
                    inner.missing_relay = None;
                    self.wake.notify_all();
                }
            }
            RemoteEvent::Volume { level, max, muted } => {
                inner.volume = Some(Volume { level, max, muted });
            }
            RemoteEvent::Focus {
                app,
                counter,
                field,
            } => {
                inner.app = app;
                inner.counter = counter;
                inner.field = field;
            }
            RemoteEvent::FieldShown(field) => inner.field = field,
            // Some apps give the counters only here.
            RemoteEvent::Edited {
                counter,
                field_counter,
            } => {
                if inner.counter == 0 {
                    inner.counter = counter;
                }
                if inner.field.counter == 0 {
                    inner.field.counter = field_counter;
                }
            }
            _ => return,
        }
        drop(inner);
        (self.changed)();
    }
}

impl Pairing {
    fn answer(&mut self) -> Result<PairingAnswer, String> {
        loop {
            if let Some(message) = self.frames.next().map_err(|e| explain(&malformed(e)))? {
                return PairingAnswer::parse(&message).map_err(|e| explain(&malformed(e)));
            }
            let data = self.link.read().map_err(|f| explain(&f))?;
            if data.is_empty() {
                return Err("The TV broke off the pairing. Try again.".into());
            }
            self.frames.push(&data);
        }
    }
}

const NO_ANSWER: &str = "The TV's remote service does not answer. Check that “Android TV Remote Service” is enabled in the TV's settings, under Apps, or connect telka to it again.";

fn no_relay(relay: &str) -> String {
    format!(
        "The relay at {relay} does not answer. telka needs it to reach the TV's remote service. Check that it is running."
    )
}

fn explain(failure: &Failure) -> String {
    match failure {
        Failure::Lost(error) => {
            eprintln!("telka: no pairing with the remote service: {error}");
            NO_ANSWER.into()
        }
        Failure::Refused(error) => format!("The TV's remote service refused telka: {error}"),
        Failure::NoRelay { relay, .. } => no_relay(relay),
    }
}

fn malformed(_: wire::Malformed) -> Failure {
    Failure::Lost("the service sent something unknown".into())
}
