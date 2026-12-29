//! The phone remote: a small HTTP server on the local network, the page it serves and the JSON
//! API behind that page. See the README for the endpoints.
//!
//! What acts on the TV is behind [`Host`], which `android.rs` implements, so that everything else
//! runs in tests on a desktop.
//!
//! One thread accepts connections, one sends live updates, and each request gets a short-lived
//! thread. Nothing wakes up while no phone is connected.

#[cfg(target_os = "android")]
mod android;
mod auth;
mod cover;
mod http;
mod link;
pub mod player;
mod power;
mod system;

use std::io::Write;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[cfg(target_os = "android")]
pub use android::{address_hint, changed, start};

use crate::catalog::Catalog;
use crate::config;
use crate::input::Action;
use auth::{Auth, CODE_LIFETIME, Refusal, is_local};
use http::{Request, Response};
use link::Link;
use player::{PlayerCommand, PlayerControl};
use power::Wake;
use system::{Connector, SystemRemote, key};

/// Requests handled at once. A browser opens up to six connections.
const MAX_REQUESTS: usize = 24;
/// Phones with the page open.
const MAX_LISTENERS: usize = 8;
const COOKIE: &str = "telka";
/// 400 days, the longest that browsers accept. Every visit renews it.
const COOKIE_AGE: u32 = 400 * 24 * 60 * 60;

/// What the server needs from the TV. Errors are messages for the user.
pub trait Host: Send + Sync + 'static {
    /// Whether telka is on screen. Only then can it be driven by [`Host::press`].
    fn foreground(&self) -> bool;
    /// Drives telka itself. `repeat` is true while a button is held.
    fn press(&self, action: Action, repeat: bool) -> Result<(), String>;
    /// Shows a pairing code on the TV, or hides it. `paired` tells whether any phone is paired.
    fn show_code(&self, code: Option<&str>, paired: bool);
    /// The catalog was changed from the phone.
    fn catalog_changed(&self) -> Result<(), String>;
    /// PNG.
    fn icon(&self, package: &str) -> Option<Vec<u8>>;
    fn launch(&self, package: &str) -> Result<(), String>;
    fn front(&self) -> Result<(), String>;
    fn open(&self, link: &Link) -> Result<(), String>;
    fn inputs(&self) -> Result<Value, String>;
    fn switch_input(&self, id: &str) -> Result<(), String>;
    /// Whether the TV is on, rather than asleep with its screen off.
    fn awake(&self) -> bool;
    /// Keeps the processor from sleeping, for as long as it takes to wake the TV.
    fn stay_running(&self, running: bool);
    /// Asks for the screen to be turned on. Whether that works, only [`Host::awake`] tells.
    fn wake(&self, how: Wake) -> Result<(), String>;
    /// A JSON object with everything that the page shows live. Equal when nothing has changed.
    fn state(&self) -> Result<Value, String>;
    /// Milliseconds on the clock that `media.updated` in the state refers to.
    fn now(&self) -> i64;
    /// JPEG.
    fn art(&self) -> Option<Vec<u8>>;
    fn control_media(&self, action: &str, position: i64) -> Result<(), String>;
    fn change_volume(&self, action: &str) -> Result<(), String>;
}

#[derive(Deserialize)]
struct Key {
    key: String,
    #[serde(default)]
    repeat: bool,
    /// For a long press in other apps. telka itself has none.
    hold: Option<Hold>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Hold {
    Start,
    End,
}

enum Event {
    Changed,
    Listener(TcpStream),
}

pub struct Server {
    host: Box<dyn Host>,
    player: Box<dyn PlayerControl>,
    /// Controls the other apps. Only ever used for a paired phone.
    system: Arc<SystemRemote>,
    catalog: Arc<Mutex<Catalog>>,
    auth: Mutex<Auth>,
    /// Names under which the page may be opened.
    hosts: Vec<String>,
    /// The answer to requests under any other name.
    wrong_name: String,
    events: Sender<Event>,
    /// When the TV was last turned on or off from here. Held while that takes.
    switched: Mutex<Option<Instant>>,
    requests: AtomicUsize,
}

impl Server {
    /// Listens on all IPv4 addresses. Returns the server and the port it got. `data_dir` keeps
    /// what is paired.
    pub fn start(
        config: &config::Remote,
        data_dir: &Path,
        catalog: Arc<Mutex<Catalog>>,
        host: Box<dyn Host>,
        player: Box<dyn PlayerControl>,
        connector: Box<dyn Connector>,
    ) -> Result<(Arc<Self>, u16), String> {
        let port = config.port;
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("The phone remote cannot use port {port}: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let (events, received) = channel();
        let system = SystemRemote::new(connector, data_dir.join("system-remote.toml"), {
            let events = events.clone();
            move || {
                let _ = events.send(Event::Changed);
            }
        });
        let server = Arc::new(Self {
            host,
            player,
            system,
            catalog,
            auth: Mutex::new(Auth::load(data_dir.join("devices.toml"))),
            hosts: allowed_hosts(config),
            wrong_name: match &config.address {
                Some(address) => format!("Open the remote at {address} or by the TV's IP address."),
                None => "Open the remote by the TV's IP address.".into(),
            },
            events,
            switched: Mutex::new(None),
            requests: AtomicUsize::new(0),
        });
        spawn("remote-events", {
            let server = server.clone();
            move || server.send_updates(&received)
        })?;
        spawn("remote-accept", {
            let server = server.clone();
            move || server.accept(&listener)
        })?;
        Ok((server, port))
    }

    /// Tells the phones that something in the state may be different.
    pub fn changed(&self) {
        let _ = self.events.send(Event::Changed);
    }

    pub fn has_devices(&self) -> bool {
        lock(&self.auth).has_devices()
    }

    fn accept(self: &Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // For example, too many open files.
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            if !stream.peer_addr().is_ok_and(|peer| is_local(peer.ip())) {
                continue;
            }
            if self.requests.fetch_add(1, Ordering::Relaxed) >= MAX_REQUESTS {
                self.requests.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let server = self.clone();
            let spawned = spawn("remote-request", move || {
                server.serve(stream);
                server.requests.fetch_sub(1, Ordering::Relaxed);
            });
            if spawned.is_err() {
                self.requests.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn serve(self: &Arc<Self>, mut stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let Some(request) = Request::read(&mut stream) else {
            return;
        };
        if (request.method.as_str(), request.path.as_str()) == ("GET", "/api/events")
            && self.check(&request).is_none()
        {
            let _ = self.events.send(Event::Listener(stream));
            return;
        }
        let _ = self.respond(&request).write(&mut stream);
    }

    fn respond(self: &Arc<Self>, request: &Request) -> Response {
        if !request.names_this_device(&self.hosts) {
            return Response::error(403, &self.wrong_name);
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", path) if !path.starts_with("/api/") => self.page(request),
            ("POST", "/api/pair/start") if request.same_origin() => self.start_pairing(),
            ("POST", "/api/pair") if request.same_origin() => self.finish_pairing(request),
            _ => match self.check(request) {
                Some(refusal) => refusal,
                None => self.api(request).unwrap_or_else(|response| response),
            },
        }
    }

    /// The answer to a request that must not reach the API.
    fn check(&self, request: &Request) -> Option<Response> {
        if !request.names_this_device(&self.hosts)
            || (request.method != "GET" && !request.same_origin())
        {
            return Some(Response::error(403, "This request came from another page."));
        }
        let paired = token(request).is_some_and(|token| lock(&self.auth).accepts(token));
        (!paired).then(|| Response::error(401, "This device is not paired."))
    }

    /// The page holds nothing private, so it needs no pairing. It is written in web/, and built into
    /// web/dist/ with `bun run build`.
    fn page(&self, request: &Request) -> Response {
        macro_rules! web {
            ($file:literal) => {
                include_bytes!(concat!("../../web/dist/", $file))
            };
        }
        let (content_type, body): (_, &[u8]) = match request.path.as_str() {
            "/" => ("text/html; charset=utf-8", web!("index.html")),
            "/app.css" => ("text/css; charset=utf-8", web!("app.css")),
            "/app.js" => ("text/javascript; charset=utf-8", web!("app.js")),
            "/Geist.ttf" => ("font/ttf", web!("Geist.ttf")),
            "/GeistMono.ttf" => ("font/ttf", web!("GeistMono.ttf")),
            "/manifest.webmanifest" => ("application/manifest+json", web!("manifest.webmanifest")),
            "/favicon.svg" => ("image/svg+xml", web!("favicon.svg")),
            "/favicon.ico" => ("image/x-icon", web!("favicon.ico")),
            "/apple-touch-icon.png" => ("image/png", web!("apple-touch-icon.png")),
            "/icon-192.png" => ("image/png", web!("icon-192.png")),
            "/icon-512.png" => ("image/png", web!("icon-512.png")),
            "/icon-maskable-192.png" => ("image/png", web!("icon-maskable-192.png")),
            "/icon-maskable-512.png" => ("image/png", web!("icon-maskable-512.png")),
            _ => return Response::error(404, "There is nothing here."),
        };
        let mut response = Response::new(200, content_type, body)
            .with("Cache-Control", "no-cache")
            .with(
                "Content-Security-Policy",
                "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                 img-src 'self' data: https:; font-src 'self'; connect-src 'self'; manifest-src 'self'; \
                 frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
            )
            .with("Referrer-Policy", "no-referrer");
        if request.path == "/"
            && let Some(token) = token(request)
            && lock(&self.auth).accepts(token)
        {
            response = response.with("Set-Cookie", cookie(token, COOKIE_AGE, request));
        }
        response
    }

    fn start_pairing(self: &Arc<Self>) -> Response {
        let (result, paired) = {
            let mut auth = lock(&self.auth);
            (auth.start_pairing(Instant::now()), auth.has_devices())
        };
        let (code, lifetime) = match result {
            Ok(pairing) => pairing,
            Err(refusal) => return refused(&refusal),
        };
        self.host.show_code(Some(&code), paired);
        // Only once per code, or repeated requests would pile up threads.
        if lifetime == CODE_LIFETIME {
            let server = self.clone();
            let _ = spawn("remote-code", move || {
                thread::sleep(lifetime);
                let auth = lock(&server.auth);
                // Another code may be on screen by now.
                if auth.code_expired(Instant::now()) {
                    server.host.show_code(None, auth.has_devices());
                }
            });
        }
        Response::json(200, &json!({ "expires": lifetime.as_secs() }))
    }

    fn finish_pairing(&self, request: &Request) -> Response {
        #[derive(Deserialize)]
        struct Body {
            code: String,
        }
        let Ok(Body { code }) = body(request) else {
            return bad_request();
        };
        let (result, paired) = {
            let mut auth = lock(&self.auth);
            let result = auth.finish_pairing(code.trim(), Instant::now());
            (result, auth.has_devices())
        };
        match result {
            Ok(token) => {
                self.host.show_code(None, paired);
                // Also for clients that keep no cookies: `Authorization: Bearer <token>`.
                Response::json(200, &json!({ "token": token }))
                    .with("Set-Cookie", cookie(&token, COOKIE_AGE, request))
            }
            Err(refusal) => {
                if refusal != Refusal::WrongCode {
                    self.host.show_code(None, paired);
                }
                refused(&refusal)
            }
        }
    }

    /// Both variants are answers; `Err` only allows `?`.
    fn api(&self, request: &Request) -> Result<Response, Response> {
        #[derive(Deserialize)]
        struct Text {
            #[serde(default)]
            delete: usize,
            #[serde(default)]
            text: String,
            #[serde(default)]
            enter: bool,
        }
        #[derive(Deserialize)]
        struct Power {
            on: bool,
        }
        #[derive(Deserialize)]
        struct Code {
            code: String,
        }
        #[derive(Deserialize)]
        struct Package {
            package: String,
        }
        #[derive(Deserialize)]
        struct Hide {
            package: String,
            hidden: bool,
        }
        #[derive(Deserialize)]
        struct Pin {
            pinned: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Input {
            id: String,
        }
        #[derive(Deserialize)]
        struct Open {
            url: String,
        }
        #[derive(Deserialize)]
        struct Control {
            action: String,
            #[serde(default)]
            position: i64,
        }

        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/state") => {
                let state = self.state().map_err(failed)?;
                Ok(Response::json(200, &self.stamped(state)))
            }
            ("POST", "/api/unpair") => {
                let token = token(request).unwrap_or_default();
                let (result, paired) = {
                    let mut auth = lock(&self.auth);
                    (auth.forget(token), auth.has_devices())
                };
                result.map_err(failed)?;
                self.host.show_code(None, paired);
                Ok(Response::json(200, &json!({})).with("Set-Cookie", cookie("", 0, request)))
            }
            ("POST", "/api/key") => done(self.press(&body(request)?)?),
            ("POST", "/api/text") => {
                let Text {
                    delete,
                    text,
                    enter,
                } = body(request)?;
                if self.host.foreground() {
                    return Err(failed("There is nothing to type into in telka.".into()));
                }
                done(self.system.edit(delete, &text, enter))
            }
            ("GET", "/api/power") => Ok(Response::json(200, &json!({ "state": self.power() }))),
            ("POST", "/api/power") => {
                let Power { on } = body(request)?;
                let answer = self.switch(on).map_err(|error| {
                    let state = self.power();
                    Response::json(409, &json!({ "error": error, "state": state }))
                })?;
                Ok(Response::json(200, &answer))
            }
            ("POST", "/api/system/pair/start") => {
                let lifetime = self.system.start_pairing().map_err(failed)?;
                Ok(Response::json(
                    200,
                    &json!({ "expires": lifetime.as_secs() }),
                ))
            }
            ("POST", "/api/system/pair") => {
                let Code { code } = body(request)?;
                done(self.system.finish_pairing(&code))
            }
            ("POST", "/api/system/pair/cancel") => {
                self.system.cancel_pairing();
                done(Ok(()))
            }
            ("POST", "/api/front") => done(self.host.front()),
            ("GET", "/api/apps") => {
                let catalog = lock(&self.catalog);
                let answer = json!({ "revision": catalog.revision(), "apps": catalog.apps() });
                Ok(Response::json(200, &answer))
            }
            ("GET", "/api/apps/icon") => {
                let package = request.query("package").unwrap_or_default();
                self.known(package)?;
                let icon = self.host.icon(package).ok_or_else(not_found)?;
                Ok(Response::new(200, "image/png", icon)
                    .with("Cache-Control", "private, max-age=604800"))
            }
            ("POST", "/api/apps/launch") => {
                let Package { package } = body(request)?;
                self.known(&package)?;
                done(self.host.launch(&package))
            }
            ("POST", "/api/apps/hide") => {
                let Hide { package, hidden } = body(request)?;
                self.known(&package)?;
                let mut catalog = lock(&self.catalog);
                if catalog.on_home(&package) {
                    let error = "The config file puts this app on the home screen.";
                    return Err(failed(error.into()));
                }
                catalog.set_hidden(&package, hidden);
                drop(catalog);
                self.changed();
                done(self.host.catalog_changed())
            }
            ("POST", "/api/apps/pin") => {
                let Pin { pinned } = body(request)?;
                lock(&self.catalog).set_pinned(pinned);
                self.changed();
                done(self.host.catalog_changed())
            }
            ("GET", "/api/inputs") => {
                let inputs = self.host.inputs().map_err(failed)?;
                Ok(Response::json(200, &json!({ "inputs": inputs })))
            }
            ("POST", "/api/inputs/switch") => {
                let Input { id } = body(request)?;
                done(self.host.switch_input(&id))
            }
            ("POST", "/api/open") => {
                let Open { url } = body(request)?;
                let link = link::parse(&url)
                    .ok_or_else(|| Response::error(400, "That is not a YouTube or Twitch link."))?;
                done(self.host.open(&link))
            }
            ("POST", "/api/media") => {
                let Control { action, position } = body(request)?;
                done(self.control_media(&action, position.max(0)))
            }
            ("GET", "/api/media/art") => {
                let art = self.host.art().filter(|art| !art.is_empty());
                Ok(Response::new(200, "image/jpeg", art.ok_or_else(not_found)?)
                    .with("Cache-Control", "private, max-age=3600"))
            }
            ("POST", "/api/volume") => {
                let Control { action, .. } = body(request)?;
                done(self.change_volume(&action))
            }
            ("GET", "/api/player") => {
                let state = json!({ "player": self.player.state() });
                Ok(Response::json(200, &state))
            }
            ("POST", "/api/player") => {
                let command: PlayerCommand = body(request)?;
                done(self.player.command(command))
            }
            _ => Err(not_found()),
        }
    }

    /// In telka itself as before, in any other app through the TV's remote service.
    fn press(&self, key: &Key) -> Result<Result<(), String>, Response> {
        let action = action(&key.key).ok_or_else(bad_request)?;
        // Wherever it was pressed, it must not stay down.
        if key.hold == Some(Hold::End) {
            return Ok(self.system.release());
        }
        if self.host.foreground() {
            return Ok(self.host.press(action, key.repeat));
        }
        let code = match action {
            Action::Up => key::UP,
            Action::Down => key::DOWN,
            Action::Left => key::LEFT,
            Action::Right => key::RIGHT,
            Action::Select => key::CENTER,
            Action::Back => key::BACK,
            // Works without the service too.
            Action::Home if !self.system.is_ready() => return Ok(self.host.front()),
            Action::Home => key::HOME,
            _ => return Err(bad_request()),
        };
        Ok(match key.hold {
            Some(_) => self.system.hold(code),
            None => self.system.press(code),
        })
    }

    /// An app that announces what it plays is controlled through that. Others get the keys that
    /// a remote would send.
    fn control_media(&self, action: &str, position: i64) -> Result<(), String> {
        let code = match action {
            "play" => key::PLAY,
            "pause" => key::PAUSE,
            "toggle" => key::PLAY_PAUSE,
            "stop" => key::STOP,
            "next" => key::NEXT,
            "previous" => key::PREVIOUS,
            "rewind" => key::REWIND,
            "forward" => key::FORWARD,
            _ => return self.host.control_media(action, position),
        };
        let by_key = !self.host.foreground() && self.system.is_ready();
        if by_key && self.host.state()?["media"].is_null() {
            return self.system.press(code);
        }
        self.host.control_media(action, position)
    }

    /// The volume keys do what those of the TV's own remote do, also when the sound comes from an
    /// amplifier or soundbar on HDMI. The volume that apps may set is only that of the TV.
    fn change_volume(&self, action: &str) -> Result<(), String> {
        let code = match action {
            "up" => key::VOLUME_UP,
            "down" => key::VOLUME_DOWN,
            "mute" => key::VOLUME_MUTE,
            _ => return Err("Unknown action.".into()),
        };
        if self.system.is_ready() {
            return self.system.press(code);
        }
        self.host.change_volume(action)
    }

    fn known(&self, package: &str) -> Result<(), Response> {
        let known = lock(&self.catalog).contains(package);
        known.then_some(()).ok_or_else(not_found)
    }

    fn state(&self) -> Result<Value, String> {
        let mut state = self.host.state()?;
        cover::resolve(&mut state["media"]);
        state["power"] = json!(self.power());
        state["apps"] = json!(lock(&self.catalog).revision());
        state["player"] = json!(self.player.state());
        state["system"] = self.system.state();
        // Where apps cannot set the volume, the service may still know it.
        if state["volume"]["fixed"] == json!(true)
            && let Some(volume) = self.system.volume()
        {
            state["volume"] = json!({
                "level": volume.level, "max": volume.max, "muted": volume.muted, "fixed": false,
            });
        }
        Ok(state)
    }

    /// Adds the time, by which the page works out the current position in what is playing.
    fn stamped(&self, mut state: Value) -> Value {
        state["now"] = json!(self.host.now());
        state
    }

    /// Server-sent events: the whole state, whenever it is different.
    fn send_updates(&self, received: &Receiver<Event>) {
        let mut listeners: Vec<TcpStream> = Vec::new();
        let mut sent = Value::Null;
        loop {
            let event = if listeners.is_empty() {
                received.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                received.recv_timeout(Duration::from_secs(20))
            };
            let mut added = Vec::new();
            match event {
                Ok(Event::Listener(stream)) => added.push(stream),
                Ok(Event::Changed) if listeners.is_empty() => continue,
                Ok(Event::Changed) => {
                    // One action often causes several changes in a row.
                    thread::sleep(Duration::from_millis(40));
                }
                Err(RecvTimeoutError::Timeout) => {
                    // The only way to notice a phone that vanished, and for the phone, that the TV did.
                    let alive = b"event: alive\ndata: 1\n\n";
                    listeners.retain_mut(|stream| stream.write_all(alive).is_ok());
                    if !listeners.is_empty() {
                        self.system.touch();
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            for event in received.try_iter() {
                if let Event::Listener(stream) = event {
                    added.push(stream);
                }
            }
            let state = match self.state() {
                Ok(state) => state,
                Err(error) => {
                    eprintln!("telka: {error}");
                    continue;
                }
            };
            let message = format!("data: {}\n\n", self.stamped(state.clone()));
            if state["power"] == "on" && sent["power"] == "asleep" {
                self.system.hurry();
            }
            if state != sent {
                listeners.retain_mut(|stream| stream.write_all(message.as_bytes()).is_ok());
                sent = state;
            }
            for mut stream in added {
                let start = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                     Cache-Control: no-store\r\nX-Accel-Buffering: no\r\n\
                     Connection: close\r\n\r\nretry: 2000\n{message}"
                );
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                if stream.write_all(start.as_bytes()).is_ok() {
                    if listeners.len() == MAX_LISTENERS {
                        listeners.remove(0);
                    }
                    listeners.push(stream);
                    self.system.touch();
                }
            }
        }
    }
}

/// The configured names, and the one in the address that the TV shows.
fn allowed_hosts(config: &config::Remote) -> Vec<String> {
    let shown = config.address.as_deref().and_then(http::url_host);
    let shown = shown.map(str::to_owned);
    config.hosts.iter().cloned().chain(shown).collect()
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
    thread::Builder::new()
        .name(name.into())
        .stack_size(512 * 1024)
        .spawn(work)
        .map(drop)
        .map_err(|e| format!("The phone remote cannot start a thread: {e}"))
}

/// A panic in another thread must not take the remote down.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn token(request: &Request) -> Option<&str> {
    let bearer = |value: &'_ str| value.starts_with("Bearer ");
    match request.header("authorization").filter(|v| bearer(v)) {
        Some(value) => Some(&value["Bearer ".len()..]),
        None => request.cookie(COOKIE),
    }
}

fn cookie(token: &str, age: u32, request: &Request) -> String {
    // Without HTTPS, browsers would drop a secure cookie.
    let secure = if request.is_https() { "; Secure" } else { "" };
    format!("{COOKIE}={token}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{secure}")
}

fn action(key: &str) -> Option<Action> {
    Some(match key {
        "up" => Action::Up,
        "down" => Action::Down,
        "left" => Action::Left,
        "right" => Action::Right,
        "ok" => Action::Select,
        "back" => Action::Back,
        "home" => Action::Home,
        _ => return None,
    })
}

fn body<T: DeserializeOwned>(request: &Request) -> Result<T, Response> {
    serde_json::from_slice(&request.body).map_err(|_| bad_request())
}

fn done(result: Result<(), String>) -> Result<Response, Response> {
    result
        .map(|()| Response::json(200, &json!({})))
        .map_err(failed)
}

fn failed(message: String) -> Response {
    Response::error(409, &message)
}

fn bad_request() -> Response {
    Response::error(400, "The request is malformed.")
}

fn not_found() -> Response {
    Response::error(404, "There is nothing here.")
}

fn refused(refusal: &Refusal) -> Response {
    match refusal {
        Refusal::WrongCode => Response::error(403, "Wrong code. Check the TV and try again."),
        Refusal::NoCode => Response::error(403, "That code has expired."),
        Refusal::LockedOut => Response::error(429, "Too many wrong codes. Try again in a minute."),
        Refusal::CannotSave(error) => Response::error(503, error),
    }
}

#[cfg(test)]
mod tests;
