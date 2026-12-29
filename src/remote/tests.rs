use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::AtomicBool;

use super::player::{PlayerState, Shared, Track, TrackKind};
use super::system::tests::{CODE, FakeService, POWER_KEY, eventually};
use super::*;
use crate::catalog::Prefs;
use crate::config::{Section, Tile};

/// Stands in for the TV, and records what it was told.
struct FakeTv {
    log: Arc<Mutex<Vec<String>>>,
    state: Arc<Mutex<Value>>,
    service: Arc<FakeService>,
    /// What wakes it.
    wakes: Arc<Mutex<Vec<Wake>>>,
}

impl FakeTv {
    fn log(&self, entry: String) {
        lock(&self.log).push(entry);
    }
}

impl Host for FakeTv {
    fn foreground(&self) -> bool {
        lock(&self.state)["foreground"] == json!(true)
    }
    fn press(&self, action: Action, _: bool) -> Result<(), String> {
        self.log(format!("press {action:?}"));
        Ok(())
    }
    fn show_code(&self, code: Option<&str>, paired: bool) {
        self.log(format!("code {} {paired}", code.unwrap_or("-")));
    }
    fn catalog_changed(&self) -> Result<(), String> {
        self.log("catalog".into());
        Ok(())
    }
    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        Some(include_bytes!("../../web/dist/icon-192.png").to_vec())
    }
    fn launch(&self, package: &str) -> Result<(), String> {
        self.log(format!("launch {package}"));
        Ok(())
    }
    fn front(&self) -> Result<(), String> {
        lock(&self.state)["foreground"] = json!(true);
        Ok(())
    }
    fn open(&self, link: &Link) -> Result<(), String> {
        self.log(format!("open {}", link.urls[0]));
        Ok(())
    }
    fn inputs(&self) -> Result<Value, String> {
        Ok(json!([
            {"id": "HW5", "label": "HDMI 1", "hdmi": true, "state": "connected"},
            {"id": "HW6", "label": "HDMI 2", "hdmi": true, "state": "disconnected"},
            {"id": "HW7", "label": "HDMI 3", "hdmi": true, "state": "disconnected"},
            {"id": "HDMI100004", "label": "PlayStation 5", "hdmi": true, "parent": "HW5", "state": "standby"},
        ]))
    }
    fn switch_input(&self, id: &str) -> Result<(), String> {
        self.log(format!("input {id}"));
        Err("The TV no longer has this input.".into())
    }
    fn awake(&self) -> bool {
        self.service.awake.load(Ordering::Relaxed)
    }
    fn stay_running(&self, _: bool) {}
    fn wake(&self, how: Wake) -> Result<(), String> {
        self.log(format!("wake {how:?}"));
        if lock(&self.wakes).contains(&how) {
            self.service.awake.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
    fn state(&self) -> Result<Value, String> {
        Ok(lock(&self.state).clone())
    }
    fn now(&self) -> i64 {
        0
    }
    fn art(&self) -> Option<Vec<u8>> {
        None
    }
    fn control_media(&self, action: &str, position: i64) -> Result<(), String> {
        self.log(format!("media {action} {position}"));
        let mut state = lock(&self.state);
        if action == "toggle" {
            let playing = state["media"]["playing"] == json!(true);
            state["media"]["playing"] = json!(!playing);
            state["media"]["speed"] = json!(u8::from(!playing));
        }
        Ok(())
    }
    fn change_volume(&self, action: &str) -> Result<(), String> {
        let mut state = lock(&self.state);
        let level = state["volume"]["level"].as_i64().unwrap_or_default();
        match action {
            "up" => state["volume"]["level"] = json!(level + 1),
            "down" => state["volume"]["level"] = json!(level - 1),
            _ => {
                let muted = state["volume"]["muted"] == json!(true);
                state["volume"]["muted"] = json!(!muted);
            }
        }
        Ok(())
    }
}

static NO_VIDEO: Shared = Shared::new(|_| {});

struct Fixture {
    server: Arc<Server>,
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
    state: Arc<Mutex<Value>>,
    service: Arc<FakeService>,
    wakes: Arc<Mutex<Vec<Wake>>>,
    _dir: tempfile::TempDir,
}

struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

fn sample_state() -> Value {
    json!({
        "foreground": true, "mayStart": true, "mediaAccess": true, "lowRam": false,
        "sounding": true, "inputs": 0,
        "volume": {"level": 7, "max": 15, "muted": false, "fixed": false},
        "media": {
            "package": "spotify", "app": "Spotify", "title": "Weird Fishes / Arpeggi",
            "artist": "Radiohead", "duration": 318_000, "position": 84_000, "updated": 0,
            "speed": 1, "playing": true, "canSeek": true, "canNext": true, "canPrevious": true,
        },
    })
}

fn start(port: u16, player: Box<dyn PlayerControl>) -> Fixture {
    let apps = [
        ("Disclaimer Customization", "disclaimer"),
        ("Netflix", "netflix"),
        ("Prime Video", "prime"),
        ("Settings", "settings"),
        ("SmartTube", "smarttube"),
        ("Spotify", "spotify"),
        ("Twitch", "twitch"),
        ("VLC", "vlc"),
        ("YouTube", "youtube"),
    ];
    let installed = apps.map(|(title, package)| Tile::App {
        title: title.into(),
        package: package.into(),
    });
    let home = [Section {
        name: "Watch".into(),
        tiles: vec![Tile::App {
            title: "Music".into(),
            package: "spotify".into(),
        }],
    }];
    let catalog = Catalog::new(installed.into(), &home, vec![], Prefs::default());
    let (log, state) = (Arc::default(), Arc::new(Mutex::new(sample_state())));
    let service = FakeService::start();
    let wakes = Arc::new(Mutex::new(vec![Wake::Lock]));
    let host = FakeTv {
        log: Arc::clone(&log),
        state: Arc::clone(&state),
        service: Arc::clone(&service),
        wakes: Arc::clone(&wakes),
    };
    let dir = tempfile::tempdir().unwrap();
    let config = config::Remote {
        port,
        address: Some("http://tv.lan:8080".into()),
        ..config::Remote::default()
    };
    let (server, port) = Server::start(
        &config,
        dir.path(),
        Arc::new(Mutex::new(catalog)),
        Box::new(host),
        player,
        service.connector(),
    )
    .unwrap();
    Fixture {
        server,
        port,
        log,
        state,
        service,
        wakes,
        _dir: dir,
    }
}

impl Fixture {
    fn new() -> Self {
        start(0, Box::new(&NO_VIDEO))
    }

    fn connect(&self, request: &str) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream
    }

    fn send(&self, method: &str, path: &str, headers: &str, body: &str) -> Answer {
        let mut stream = self.connect(&format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        ));
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        // Pictures are not text.
        let answer = String::from_utf8_lossy(&answer);
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head: head.into(),
            body: body.into(),
        }
    }

    /// Returns the header that carries the cookie.
    fn pair(&self) -> String {
        assert_eq!(self.send("POST", "/api/pair/start", "", "").status, 200);
        let shown = lock(&self.log).last().unwrap().clone();
        let code = shown.split(' ').nth(1).unwrap().to_owned();
        let body = json!({ "code": code }).to_string();
        let answer = self.send("POST", "/api/pair", "", &body);
        assert_eq!(answer.status, 200);
        let cookie = answer.head.split("Set-Cookie: ").nth(1).unwrap();
        assert!(cookie.contains("HttpOnly; SameSite=Strict"));
        assert!(!cookie.contains("Secure"));
        format!("Cookie: {}\r\n", cookie.split(';').next().unwrap())
    }
}

#[test]
fn nothing_but_the_page_works_without_pairing() {
    let tv = Fixture::new();
    for path in ["/", "/app.css", "/app.js", "/manifest.webmanifest"] {
        assert_eq!(tv.send("GET", path, "", "").status, 200, "{path}");
    }
    for path in ["/api/state", "/api/events", "/api/apps", "/api/nothing"] {
        assert_eq!(tv.send("GET", path, "", "").status, 401, "{path}");
    }
    let forged = "Cookie: telka=\r\n";
    let key = r#"{"key":"up"}"#;
    assert_eq!(tv.send("POST", "/api/key", "", key).status, 401);
    assert_eq!(tv.send("POST", "/api/key", forged, key).status, 401);
    for (path, body) in [
        ("/api/text", r#"{"text":"x"}"#),
        ("/api/power", r#"{"on":false}"#),
        ("/api/system/pair/start", ""),
        ("/api/system/pair", r#"{"code":"44ABCD"}"#),
        ("/api/system/pair/cancel", ""),
    ] {
        assert_eq!(tv.send("POST", path, "", body).status, 401, "{path}");
    }
    assert_eq!(tv.send("GET", "/api/power", "", "").status, 401);
    assert!(lock(&tv.log).is_empty());
}

#[test]
fn every_file_of_the_page_is_served() {
    let tv = Fixture::new();
    let manifest = include_str!("../../web/dist/manifest.webmanifest");
    let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
    let mut icons: Vec<_> = manifest["icons"].as_array().unwrap().iter().collect();
    let linked = [
        json!({ "src": "/favicon.svg", "type": "image/svg+xml" }),
        json!({ "src": "/favicon.ico", "type": "image/x-icon" }),
        json!({ "src": "/apple-touch-icon.png", "type": "image/png" }),
    ];
    icons.extend(&linked);
    let page = include_str!("../../web/dist/index.html");
    for icon in &linked {
        let href = format!("href={}", icon["src"]);
        assert!(page.contains(&href), "{href}");
    }
    for path in ["/app.js", "/app.css"] {
        assert!(page.contains(&format!("\"{path}\"")), "{path}");
        assert_eq!(tv.send("GET", path, "", "").status, 200, "{path}");
    }
    let style = include_str!("../../web/dist/app.css");
    for font in ["/Geist.ttf", "/GeistMono.ttf"] {
        assert!(style.contains(font), "{font}");
        assert_eq!(tv.send("GET", font, "", "").status, 200, "{font}");
    }
    for icon in icons {
        let path = icon["src"].as_str().unwrap();
        let answer = tv.send("GET", path, "", "");
        assert_eq!(answer.status, 200, "{path}");
        let content_type = format!("Content-Type: {}\r\n", icon["type"].as_str().unwrap());
        assert!(answer.head.contains(&content_type), "{path}");
    }
}

#[test]
fn a_paired_phone_drives_the_tv() {
    let tv = Fixture::new();
    assert!(!tv.server.has_devices());
    let phone = tv.pair();
    assert!(tv.server.has_devices());
    lock(&tv.log).clear();
    let post = |path: &str, body: &str| tv.send("POST", path, &phone, body).status;
    assert_eq!(post("/api/key", r#"{"key":"up"}"#), 200);
    assert_eq!(post("/api/key", r#"{"key":"sideways"}"#), 400);
    assert_eq!(post("/api/key", "nonsense"), 400);
    assert_eq!(post("/api/apps/launch", r#"{"package":"vlc"}"#), 200);
    assert_eq!(post("/api/apps/launch", r#"{"package":"gone"}"#), 404);
    assert_eq!(post("/api/open", r#"{"url":"https://youtu.be/abc"}"#), 200);
    assert_eq!(post("/api/open", r#"{"url":"https://evil.com"}"#), 400);
    let seek = r#"{"action":"seek","position":5000}"#;
    assert_eq!(post("/api/media", seek), 200);
    assert_eq!(post("/api/inputs/switch", r#"{"id":"HW5"}"#), 409);
    assert_eq!(post("/api/player", r#"{"action":"pause"}"#), 409);
    assert_eq!(
        *lock(&tv.log),
        [
            "press Up",
            "launch vlc",
            "open https://www.youtube.com/watch?v=abc",
            "media seek 5000",
            "input HW5",
        ]
    );
    assert_eq!(post("/api/unpair", ""), 200);
    assert_eq!(post("/api/key", r#"{"key":"up"}"#), 401);
}

#[test]
fn other_apps_are_controlled_through_the_system() {
    let tv = Fixture::new();
    let phone = tv.pair();
    lock(&tv.log).clear();
    let post = |path: &str, body: &str| tv.send("POST", path, &phone, body);
    let status = |path: &str, body: &str| post(path, body).status;
    let state = || tv.send("GET", "/api/state", &phone, "").json();
    lock(&tv.state)["foreground"] = json!(false);
    lock(&tv.state)["media"] = Value::Null;

    assert_eq!(state()["media"], Value::Null);
    assert_eq!(state()["system"]["status"], "unpaired");
    let up = r#"{"key":"up"}"#;
    let refused = post("/api/key", up);
    assert_eq!(refused.status, 409);
    assert!(refused.body.contains("Control other apps"));
    // Home needs no service.
    let home = r#"{"key":"home"}"#;
    assert_eq!(status("/api/key", home), 200);
    assert_eq!(state()["foreground"], true);
    lock(&tv.state)["foreground"] = json!(false);

    let started = post("/api/system/pair/start", "");
    assert_eq!(started.json()["expires"], 180);
    let wrong = r#"{"code":"000000"}"#;
    assert_eq!(status("/api/system/pair", wrong), 409);
    let code = json!({ "code": CODE }).to_string();
    assert_eq!(status("/api/system/pair", &code), 200);
    eventually("a connection", || state()["system"]["status"] == "ready");
    tv.service.power_key.store(true, Ordering::Relaxed);

    for (path, body) in [
        ("/api/key", up),
        ("/api/key", home),
        ("/api/key", r#"{"key":"ok","hold":"start"}"#),
        ("/api/key", r#"{"key":"ok","hold":"end"}"#),
        ("/api/media", r#"{"action":"forward"}"#),
        ("/api/volume", r#"{"action":"up"}"#),
        ("/api/text", r#"{"text":"a"}"#),
        ("/api/power", r#"{"on":false}"#),
    ] {
        assert_eq!(status(path, body), 200, "{path} {body}");
    }
    let sent = [
        "06520408131003",
        "06520408031003",
        "06520408171001",
        "06520408171002",
        "065204085a1003",
        "06520408181003",
        "10aa010d1a0b08011207080110011a0161",
        "065204081a1003",
    ];
    eventually("the keys", || tv.service.received().len() == sent.len());
    assert_eq!(tv.service.received(), sent);
    assert!(lock(&tv.log).is_empty());

    // In telka itself, and for apps that announce what they play, nothing goes that way.
    lock(&tv.state)["foreground"] = json!(true);
    assert_eq!(status("/api/key", up), 200);
    assert_eq!(status("/api/text", r#"{"text":"a"}"#), 409);
    lock(&tv.state)["foreground"] = json!(false);
    lock(&tv.state)["media"] = json!({ "playing": true });
    assert_eq!(status("/api/media", r#"{"action":"next"}"#), 200);
    assert_eq!(*lock(&tv.log), ["press Up", "media next 0"]);
    assert_eq!(tv.service.received(), sent);
}

#[test]
fn a_sleeping_tv_is_turned_on() {
    let tv = Fixture::new();
    let phone = tv.pair();
    let power = |on: bool| {
        let body = json!({ "on": on }).to_string();
        tv.send("POST", "/api/power", &phone, &body)
    };
    let pause_ends = || *lock(&tv.server.switched) = None;
    let sleep = || {
        pause_ends();
        lock(&tv.log).clear();
        tv.service.awake.store(false, Ordering::Relaxed);
    };
    assert_eq!(power(true).json()["via"], Value::Null);
    // Without the remote service telka cannot turn the TV off, but on.
    assert_eq!(power(false).status, 409);
    sleep();
    let state = tv.send("GET", "/api/state", &phone, "").json();
    assert_eq!(state["power"], "asleep");
    let answer = tv.send("GET", "/api/power", &phone, "").json();
    assert_eq!(answer["state"], "asleep");
    let answer = power(true).json();
    assert_eq!(
        answer,
        json!({ "state": "on", "via": "lock", "ignored": false })
    );

    sleep();
    *lock(&tv.wakes) = vec![Wake::Activity];
    assert_eq!(power(true).json()["via"], "activity");
    assert_eq!(*lock(&tv.log), ["wake Lock", "wake Activity"]);

    sleep();
    lock(&tv.wakes).clear();
    let failed = power(true);
    assert_eq!(failed.status, 409);
    assert_eq!(failed.json()["state"], "asleep");
    assert!(failed.body.contains("did not wake up"));
}

#[test]
fn an_impatient_tap_does_not_undo_the_first() {
    let tv = Fixture::new();
    let phone = tv.pair();
    let post = |path: &str, body: &str| tv.send("POST", path, &phone, body);
    let power = |on: bool| post("/api/power", &json!({ "on": on }).to_string()).json();
    tv.service.power_key.store(true, Ordering::Relaxed);
    post("/api/system/pair/start", "");
    let code = json!({ "code": CODE }).to_string();
    assert_eq!(post("/api/system/pair", &code).status, 200);
    let state = || tv.send("GET", "/api/state", &phone, "").json();
    eventually("a connection", || state()["system"]["status"] == "ready");
    lock(&tv.log).clear();

    let ignored = |state: &str| json!({ "state": state, "via": null, "ignored": true });
    let done = |state: &str| json!({ "state": state, "via": "system", "ignored": false });
    assert_eq!(power(false), done("asleep"));
    assert_eq!(power(true), ignored("asleep"));
    assert_eq!(power(false)["state"], "asleep");
    *lock(&tv.server.switched) = None;
    // Also when the service dropped the connection meanwhile. Two phones at once are one wish.
    tv.service.cut();
    let answers = thread::scope(|scope| {
        let both = [(); 2].map(|()| scope.spawn(|| power(true)));
        both.map(|answer| answer.join().unwrap())
    });
    assert!(answers.contains(&done("on")), "{answers:?}");
    assert!(answers.iter().all(|answer| answer["state"] == "on"));
    assert_eq!(power(false), ignored("on"));
    assert_eq!(tv.service.received(), [POWER_KEY; 2]);
    assert!(lock(&tv.log).is_empty());
}

#[test]
fn apps_are_hidden_and_pinned() {
    let tv = Fixture::new();
    let phone = tv.pair();
    let home = r#"{"package":"spotify","hidden":true}"#;
    let refused = tv.send("POST", "/api/apps/hide", &phone, home);
    assert_eq!(refused.status, 409);
    let hide = r#"{"package":"netflix","hidden":true}"#;
    tv.send("POST", "/api/apps/hide", &phone, hide);
    let pin = r#"{"pinned":["vlc"]}"#;
    tv.send("POST", "/api/apps/pin", &phone, pin);
    let apps = tv.send("GET", "/api/apps", &phone, "").json()["apps"].clone();
    assert_eq!(apps[0]["title"], "VLC");
    assert_eq!(apps[0]["pinned"], true);
    let hidden: Vec<_> = apps
        .as_array()
        .unwrap()
        .iter()
        .filter(|app| app["hidden"] == true)
        .map(|app| app["title"].as_str().unwrap())
        .collect();
    assert_eq!(hidden, ["Disclaimer Customization", "Netflix"]);
    assert_eq!(lock(&tv.log).last().unwrap(), "catalog");
}

#[test]
fn other_web_pages_cannot_use_the_cookie() {
    let tv = Fixture::new();
    let phone = tv.pair();
    let key = r#"{"key":"up"}"#;
    let foreign = format!("{phone}Origin: https://evil.com\r\n");
    assert_eq!(tv.send("POST", "/api/key", &foreign, key).status, 403);
    assert_eq!(tv.send("POST", "/api/pair/start", &foreign, "").status, 403);
    let own = format!("{phone}Origin: http://127.0.0.1:{}\r\n", tv.port);
    assert_eq!(tv.send("POST", "/api/key", &own, key).status, 200);

    // The page and the API, with a cookie that would be accepted.
    let status = |request: &str, host: &str| {
        let mut stream = tv.connect(&format!(
            "{request} HTTP/1.1\r\nHost: {host}\r\n{phone}\r\n"
        ));
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer.split(' ').nth(1).unwrap().to_owned()
    };
    // The last one is from `address`.
    for host in ["telka.local", "telka.local:8080", "192.168.0.2", "tv.lan"] {
        assert_eq!(status("GET /", host), "200", "{host}");
        assert_eq!(status("GET /api/state", host), "200", "{host}");
    }
    for host in ["evil.com", "other.local", "telka.local.evil.com"] {
        assert_eq!(status("GET /", host), "403", "{host}");
        assert_eq!(status("GET /api/state", host), "403", "{host}");
        assert_eq!(status("GET /api/events", host), "403", "{host}");
    }
}

/// What a reverse proxy with HTTPS sends for a phone. `tv.lan` is in the fixture's `address`.
const PROXIED: &str =
    "Host: tv.lan\r\nX-Forwarded-Proto: https\r\nX-Forwarded-For: 192.168.0.7\r\n";

#[test]
fn a_phone_pairs_and_works_through_a_reverse_proxy() {
    let tv = Fixture::new();
    let send = |request: &str, headers: &str, body: &str| {
        let mut stream = tv.connect(&format!(
            "{request} HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        ));
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let status = answer.split(' ').nth(1).unwrap().to_owned();
        (status, answer)
    };
    let page = format!("{PROXIED}Origin: https://tv.lan\r\n");
    assert_eq!(send("POST /api/pair/start", &page, "").0, "200");
    let shown = lock(&tv.log).last().unwrap().clone();
    let code = shown.split(' ').nth(1).unwrap().to_owned();
    let body = json!({ "code": code }).to_string();
    let (status, answer) = send("POST /api/pair", &page, &body);
    assert_eq!(status, "200");
    let cookie = answer.split("Set-Cookie: ").nth(1).unwrap();
    let cookie = cookie.lines().next().unwrap();
    assert!(cookie.ends_with("; Secure"), "{cookie}");
    let cookie = format!("Cookie: {}\r\n", cookie.split(';').next().unwrap());

    let key = r#"{"key":"up"}"#;
    let phone = format!("{page}{cookie}");
    assert_eq!(send("POST /api/key", &phone, key).0, "200");
    let foreign = format!("{PROXIED}{cookie}Origin: https://evil.com\r\n");
    assert_eq!(send("POST /api/key", &foreign, key).0, "403");

    let events = tv.connect(&format!(
        "GET /api/events HTTP/1.1\r\n{PROXIED}{cookie}\r\n"
    ));
    let mut lines = BufReader::new(events).lines().map(Result::unwrap);
    assert_eq!(lines.next().unwrap(), "HTTP/1.1 200 OK");
    assert!(lines.any(|line| line.starts_with("data: ")));
}

#[test]
fn checks_the_name_and_the_origin() {
    let tv = Fixture::new();
    let answer = |host: &str, origin: &str| {
        let mut stream = tv.connect(&format!(
            "POST /api/pair/start HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\n\r\n"
        ));
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    for (host, origin) in [
        ("tv.lan", "https://tv.lan"),
        ("tv.lan", "http://tv.lan"),
        ("telka.local:8080", "http://telka.local:8080"),
        ("192.168.0.2:8080", "http://192.168.0.2:8080"),
    ] {
        let answer = answer(host, origin);
        assert!(answer.starts_with("HTTP/1.1 200"), "{host} {origin}");
    }
    for (host, origin) in [
        ("tv.lan", "https://evil.com"),
        ("tv.lan", "https://tv.lan.evil.com"),
        ("tv.lan", "null"),
        ("192.168.0.2:8080", "https://tv.lan"),
        ("evil.com", "https://evil.com"),
        ("evil.com", "https://tv.lan"),
    ] {
        let answer = answer(host, origin);
        assert!(answer.starts_with("HTTP/1.1 403"), "{host} {origin}");
    }
    let refused = answer("evil.com", "https://evil.com");
    assert!(refused.contains("Open the remote at http://tv.lan:8080 or by the TV's IP address."));
}

#[test]
fn updates_are_sent_only_when_something_changed() {
    let tv = Fixture::new();
    let phone = tv.pair();
    let stream = tv.connect(&format!(
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1\r\n{phone}\r\n"
    ));
    let mut lines = BufReader::new(stream).lines().map(Result::unwrap);
    let mut next = || {
        let line = lines.find(|line| line.starts_with("data: ")).unwrap();
        serde_json::from_str::<Value>(&line["data: ".len()..]).unwrap()
    };
    assert_eq!(next()["volume"]["level"], 7);
    tv.server.changed();
    thread::sleep(Duration::from_millis(100));
    lock(&tv.state)["volume"]["level"] = json!(8);
    tv.server.changed();
    // The first, empty change was not sent, or this would still be 7.
    assert_eq!(next()["volume"]["level"], 8);
    tv.service.awake.store(false, Ordering::Relaxed);
    tv.server.changed();
    assert_eq!(next()["power"], "asleep");
}

#[test]
fn a_silent_connection_does_not_block_others() {
    let tv = Fixture::new();
    let _silent: Vec<_> = (0..6).map(|_| tv.connect("")).collect();
    assert_eq!(tv.send("GET", "/", "", "").status, 200);
}

#[test]
fn the_players_wire_format_is_stable() {
    let command: PlayerCommand =
        serde_json::from_str(r#"{"action":"seek","position":90000}"#).unwrap();
    assert_eq!(command, PlayerCommand::Seek { position: 90_000 });
    let command: PlayerCommand = serde_json::from_str(r#"{"action":"track","id":"s1"}"#).unwrap();
    assert_eq!(command, PlayerCommand::Track { id: "s1".into() });
}

/// A player to look at in the page.
struct FakePlayer(AtomicBool);

impl PlayerControl for FakePlayer {
    fn state(&self) -> Option<PlayerState> {
        let track = |id: &str, kind, name: &str, selected| Track {
            id: id.into(),
            kind,
            name: name.into(),
            selected,
            supported: true,
        };
        std::env::var_os("TELKA_DEMO_PLAYER").map(|_| PlayerState {
            title: "Vesničko má středisková (1985)".into(),
            playing: self.0.load(Ordering::Relaxed),
            loading: false,
            position: 2_520_000,
            duration: 5_880_000,
            tracks: vec![
                track("a1", TrackKind::Audio, "Czech", true),
                track("a2", TrackKind::Audio, "English", false),
                track("s1", TrackKind::Subtitle, "English", true),
            ],
        })
    }
    fn command(&self, _: PlayerCommand) -> Result<(), String> {
        self.0.fetch_xor(true, Ordering::Relaxed);
        Ok(())
    }
}

/// Serves the page with made-up data, to work on it without a TV:
/// `cargo test demo -- --ignored --nocapture`, then open the address it prints.
#[test]
#[ignore = "runs until it is stopped"]
fn demo() {
    let tv = start(8099, Box::new(FakePlayer(AtomicBool::new(true))));
    println!("http://127.0.0.1:{}", tv.port);
    println!("Code of the TV's remote service: {CODE}");
    tv.service.power_key.store(true, Ordering::Relaxed);
    if std::env::var_os("TELKA_DEMO_OTHER_APP").is_some() {
        let mut state = lock(&tv.state);
        state["foreground"] = json!(false);
        state["media"] = Value::Null;
    }
    if std::env::var_os("TELKA_DEMO_ASLEEP").is_some() {
        tv.service.awake.store(false, Ordering::Relaxed);
    }
    let (mut shown, mut sent) = (0, 0);
    loop {
        thread::sleep(Duration::from_millis(200));
        tv.server.changed();
        let received = tv.service.received();
        for message in &received[sent..] {
            println!("to the remote service: {message}");
        }
        sent = received.len();
        let log = lock(&tv.log);
        for entry in &log[shown..] {
            println!("{entry}");
        }
        shown = log.len();
    }
}
