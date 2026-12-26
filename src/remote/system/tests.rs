//! The byte strings were made with the generated code of androidtvremote2, so they check telka's
//! hand-written messages against the original definitions.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::*;

/// What the fake service shows on its screen. Belongs to the two keys below.
pub const CODE: &str = "44ABCD";
const CLIENT_KEY: &str = "abc123010001";
const SERVER_KEY: &str = "80ff01010001";
const SECRET: &str = "446b23855b8a6d02baf4f71ecfe20431d460f80a3feb76320c5ed430f41b188f";

const RELAY: &str = "192.168.0.2:6466";

pub const POWER_KEY: &str = "065204081a1003";
const TV_ON: &str = "05c202020801";
const TV_ASLEEP: &str = "03c20200";
const NETFLIX_WITH_FIELD: &str =
    "2aa201270a1508056211636f6d2e6e6574666c69782e6e696e6a61120e088d011201783206536561726368";

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(digits: &str) -> Vec<u8> {
    let digit = |i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap();
    (0..digits.len()).step_by(2).map(digit).collect()
}

/// Speaks the service's side of the protocol, without TLS.
pub struct FakeService {
    pairing: u16,
    commands: u16,
    key: Mutex<Vec<u8>>,
    accepts: Mutex<bool>,
    /// Whether commands need a relay that is not there.
    lacks_relay: AtomicBool,
    connections: Mutex<Vec<TcpStream>>,
    /// Whether the TV is on. Only the power key and the tests change it.
    pub awake: AtomicBool,
    /// Whether the power key works, and is reported.
    pub power_key: AtomicBool,
    /// Every message after the handshake, in hexadecimal digits.
    received: Mutex<Vec<String>>,
}

impl FakeService {
    pub fn start() -> Arc<Self> {
        let listen = || TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let (pairing, commands) = (listen(), listen());
        let service = Arc::new(Self {
            pairing: pairing.local_addr().unwrap().port(),
            commands: commands.local_addr().unwrap().port(),
            key: Mutex::new(unhex(SERVER_KEY)),
            accepts: Mutex::new(true),
            lacks_relay: AtomicBool::new(false),
            connections: Mutex::default(),
            awake: AtomicBool::new(true),
            power_key: AtomicBool::new(false),
            received: Mutex::default(),
        });
        let on_pairing = service.clone();
        thread::spawn(move || {
            for stream in pairing.incoming() {
                on_pairing.pair(stream.unwrap());
            }
        });
        let on_commands = service.clone();
        thread::spawn(move || {
            for stream in commands.incoming() {
                on_commands.obey(stream.unwrap());
            }
        });
        service
    }

    pub fn connector(self: &Arc<Self>) -> Box<dyn Connector> {
        Box::new(PlainConnector(self.clone()))
    }

    fn pair(&self, mut stream: TcpStream) {
        for (expected, answer) in [
            (
                "19080210c80152120a0961747672656d6f7465120574656c6b61",
                "07080210c8015a00",
            ),
            ("10080210c801a201080a04080310061801", "08080210c801a20100"),
            ("10080210c801f201080a04080310061001", "08080210c801fa0100"),
            (
                &format!("2a080210c801c202220a20{SECRET}"),
                "0b080210c801ca02030a0100",
            ),
        ] {
            let Some(message) = receive(&mut stream) else {
                return;
            };
            assert_eq!(message, expected);
            stream.write_all(&unhex(answer)).unwrap();
        }
    }

    fn obey(self: &Arc<Self>, mut stream: TcpStream) {
        if !*lock(&self.accepts) {
            return;
        }
        // Configuration, then activation, then the power state. Cut in odd places.
        stream
            .write_all(&unhex("110a0f08ff04120a0a0254561204"))
            .unwrap();
        stream.write_all(&unhex("4d65747a")).unwrap();
        let configured = "1e0a1c08e704121718012201312a0961747672656d6f74653205312e302e30";
        assert_eq!(receive(&mut stream).as_deref(), Some(configured));
        stream.write_all(&unhex("021200")).unwrap();
        assert_eq!(receive(&mut stream).as_deref(), Some("05120308e704"));
        let power = if self.awake.load(Relaxed) {
            TV_ON
        } else {
            TV_ASLEEP
        };
        stream.write_all(&unhex(power)).unwrap();
        lock(&self.connections).push(stream.try_clone().unwrap());
        let service = self.clone();
        thread::spawn(move || {
            while let Some(message) = receive(&mut stream) {
                let toggles = message == POWER_KEY && service.power_key.load(Relaxed);
                lock(&service.received).push(message);
                if toggles {
                    let awake = !service.awake.fetch_xor(true, Relaxed);
                    service.send(if awake { TV_ON } else { TV_ASLEEP });
                }
            }
        });
    }

    pub fn send(&self, message: &str) {
        let mut connections = lock(&self.connections);
        let last = connections.last_mut().unwrap();
        last.write_all(&unhex(message)).unwrap();
    }

    pub fn received(&self) -> Vec<String> {
        lock(&self.received).clone()
    }

    pub fn cut(&self) {
        for connection in lock(&self.connections).drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }
}

/// One message with its length. All of them are shorter than 128 bytes.
fn receive(stream: &mut TcpStream) -> Option<String> {
    let mut length = [0];
    stream.read_exact(&mut length).ok()?;
    let mut message = vec![0; length[0].into()];
    stream.read_exact(&mut message).ok()?;
    Some(hex(&length) + &hex(&message))
}

/// Stands in for `SecureLink.java`, the check of the key included. That one has its own test.
struct PlainConnector(Arc<FakeService>);

struct PlainLink(TcpStream, Vec<u8>);

impl Connector for PlainConnector {
    fn connect(&self, port: u16, _: Duration, trust: Trust) -> Result<Arc<dyn Link>, Failure> {
        let key = lock(&self.0.key).clone();
        if port == COMMAND_PORT && self.0.lacks_relay.load(Relaxed) {
            return Err(Failure::NoRelay {
                relay: RELAY.into(),
                error: "timeout".into(),
            });
        }
        let port = match (port, trust) {
            (PAIRING_PORT, Trust::Pairing) => self.0.pairing,
            (COMMAND_PORT, Trust::Pinned(pin)) if pin == key => self.0.commands,
            (COMMAND_PORT, Trust::Pinned(_)) => return Err(Failure::Refused("another key".into())),
            other => panic!("{other:?}"),
        };
        let stream = TcpStream::connect(("127.0.0.1", port)).map_err(lost)?;
        Ok(Arc::new(PlainLink(stream, key)))
    }
}

fn lost(error: std::io::Error) -> Failure {
    Failure::Lost(error.to_string())
}

impl Link for PlainLink {
    fn read(&self) -> Result<Vec<u8>, Failure> {
        // Small, so that messages arrive in pieces.
        let mut buffer = [0; 5];
        let length = (&self.0).read(&mut buffer).map_err(lost)?;
        Ok(buffer[..length].to_vec())
    }
    fn write(&self, bytes: &[u8]) -> Result<(), Failure> {
        (&self.0).write_all(bytes).map_err(lost)
    }
    fn close(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
    fn client_key(&self) -> Result<Vec<u8>, Failure> {
        Ok(unhex(CLIENT_KEY))
    }
    fn server_key(&self) -> Result<Vec<u8>, Failure> {
        Ok(self.1.clone())
    }
    fn server_pin(&self) -> Result<Vec<u8>, Failure> {
        Ok(self.1.clone())
    }
}

pub fn eventually(what: &str, check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < end, "never happened: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn remote(service: &Arc<FakeService>, dir: &tempfile::TempDir) -> Arc<SystemRemote> {
    let file = dir.path().join("system-remote.toml");
    SystemRemote::new(service.connector(), file, || {})
}

fn paired() -> (Arc<FakeService>, Arc<SystemRemote>, tempfile::TempDir) {
    let (service, dir) = (FakeService::start(), tempfile::tempdir().unwrap());
    let remote = remote(&service, &dir);
    remote.start_pairing().unwrap();
    remote.finish_pairing(CODE).unwrap();
    eventually("a connection", || remote.is_ready());
    (service, remote, dir)
}

#[test]
fn messages_equal_those_of_the_reference() {
    for (message, expected) in [
        (wire::pong(300), "054a0308ac02"),
        (wire::key(key::CENTER, Direction::Start), "06520408171001"),
        (
            wire::insert(5, 141, "hi č"),
            "19aa01160805108d011a0f0801120b080410041a05686920c48d",
        ),
        (
            wire::insert(0, 0, "a"),
            "10aa010d1a0b08011207080110011a0161",
        ),
    ] {
        assert_eq!(hex(&message), expected);
    }
    let parse = |frame: &str| RemoteEvent::parse(&unhex(frame)[1..]).unwrap();
    assert_eq!(parse(TV_ON), RemoteEvent::Power(true));
    assert_eq!(parse(TV_ASLEEP), RemoteEvent::Power(false));
    let ping = "10420e08ac0210ffffffffffffffffff01";
    assert_eq!(parse(ping), RemoteEvent::Ping(300));
    let volume = RemoteEvent::Volume {
        level: 20,
        max: 100,
        muted: true,
    };
    assert_eq!(parse("0e92030b08011a0178306438144001"), volume);
    let focus = RemoteEvent::Focus {
        app: "com.netflix.ninja".into(),
        counter: 5,
        field: TextField {
            counter: 141,
            label: "Search".into(),
        },
    };
    assert_eq!(parse(NETFLIX_WITH_FIELD), focus);
    let shown = RemoteEvent::FieldShown(TextField {
        counter: 7,
        label: String::new(),
    });
    assert_eq!(parse("07b2010412020807"), shown);
    let edited = RemoteEvent::Edited {
        counter: 9,
        field_counter: 4,
    };
    assert_eq!(parse("07aa010408091004"), edited);
    let bad = PairingAnswer::parse(&unhex("0802109203"));
    assert_eq!(bad, Ok(PairingAnswer::BadSecret));
}

#[test]
fn broken_streams_are_noticed() {
    let mut frames = Frames::default();
    frames.push(&[0xac]);
    assert_eq!(frames.next(), Ok(None));
    frames.push(&[0x02, 1]);
    assert_eq!(frames.next(), Ok(None));
    let mut frames = Frames::default();
    frames.push(&[0xff; 12]);
    assert!(frames.next().is_err());
    let mut frames = Frames::default();
    frames.push(&[0xff, 0xff, 0xff, 0x7f]);
    assert!(frames.next().is_err());
    for message in [&[0x0a, 5, 1][..], &[0x0b], &[0x08], &[0x0a, 2, 0x0a, 9]] {
        assert!(RemoteEvent::parse(message).is_err(), "{message:?}");
    }
}

#[test]
fn the_secret_equals_that_of_the_reference() {
    let (client, server) = (unhex(CLIENT_KEY), unhex(SERVER_KEY));
    let secret = |code| wire::secret(&client, &server, code).map(|s| hex(&s));
    assert_eq!(secret(CODE).as_deref(), Some(SECRET));
    assert_eq!(secret("44abcd").as_deref(), Some(SECRET));
    for wrong in [
        "44abce", "45abcd", "44abc", "44abcdd", "44abcx", "+4abcd", "", "čččč",
    ] {
        assert_eq!(secret(wrong), None, "{wrong}");
    }
}

#[test]
fn pairs_once_and_connects_again_by_itself() {
    let (service, remote, dir) = paired();
    remote.press(key::CENTER).unwrap();
    eventually("the key", || service.received() == ["06520408171003"]);

    service.cut();
    eventually("the end", || !remote.is_ready());
    remote.press(key::CENTER).unwrap();
    eventually("the second key", || service.received().len() == 2);

    // After a restart of telka.
    let remote = super::tests::remote(&service, &dir);
    assert_eq!(remote.state()["status"], "connecting");
    remote.press(key::BACK).unwrap();
}

#[test]
fn wrong_codes_can_be_corrected_but_used_ones_not() {
    let (service, dir) = (FakeService::start(), tempfile::tempdir().unwrap());
    let remote = remote(&service, &dir);
    assert!(remote.press(key::UP).is_err());
    assert!(remote.finish_pairing(CODE).unwrap_err().contains("expired"));
    remote.start_pairing().unwrap();
    let error = remote.finish_pairing("44ABCE").unwrap_err();
    assert!(error.contains("Wrong code"), "{error}");
    assert_eq!(remote.state()["status"], "unpaired");
    remote.finish_pairing(CODE).unwrap();
    assert!(remote.finish_pairing(CODE).is_err());
    remote.start_pairing().unwrap();
    remote.cancel_pairing();
    assert!(remote.finish_pairing(CODE).is_err());
}

#[test]
fn a_service_with_another_key_is_refused_until_paired_again() {
    let (service, remote, _dir) = paired();
    *lock(&service.key) = unhex("90ff01010001");
    service.cut();
    eventually("the refusal", || remote.state()["status"] == "refused");
    let before = service.received();
    assert!(remote.press(key::UP).is_err());
    assert!(remote.edit(0, "secret", false).is_err());
    assert_eq!(service.received(), before);
    *lock(&service.key) = unhex(SERVER_KEY);
    remote.start_pairing().unwrap();
    remote.finish_pairing(CODE).unwrap();
    remote.press(key::UP).unwrap();
}

#[test]
fn types_into_the_field_that_has_the_focus() {
    let (service, remote, _dir) = paired();
    assert_eq!(remote.state()["field"], Value::Null);
    service.send(NETFLIX_WITH_FIELD);
    eventually("the field", || remote.state()["field"]["label"] == "Search");
    assert_eq!(remote.state()["app"], "com.netflix.ninja");
    // Its content is not passed on.
    assert!(remote.state()["field"].get("value").is_none());
    remote.edit(2, "hi\n č", true).unwrap();
    eventually("the edit", || service.received().len() == 4);
    assert_eq!(
        service.received(),
        [
            "06520408431003",
            "06520408431003",
            "19aa01160805108d011a0f0801120b080410041a05686920c48d",
            "06520408421003",
        ]
    );
    assert!(remote.edit(MAX_DELETE + 1, "", false).is_err());
}

#[test]
fn a_long_press_has_an_end() {
    let (service, remote, _dir) = paired();
    remote.hold(key::BACK).unwrap();
    remote.release().unwrap();
    remote.release().unwrap();
    remote.press(key::UP).unwrap();
    eventually("the keys", || service.received().len() == 3);
    let keys = ["06520408041001", "06520408041002", "06520408131003"];
    assert_eq!(service.received(), keys);
}

#[test]
fn the_power_key_is_pressed_only_if_the_tv_is_not_as_wanted() {
    let (service, remote, _dir) = paired();
    let press = |on| remote.press_power(on, PATIENCE);
    assert_eq!(press(true), Ok(false));
    assert_eq!(press(false), Ok(true));
    // The TV takes a moment, and an impatient second tap must not turn it on again.
    assert_eq!(press(false), Ok(false));
    let known = |on| lock(&remote.inner).on == Some(on);
    service.send(TV_ASLEEP);
    eventually("sleep", || known(false));
    assert_eq!(press(false), Ok(false));
    assert_eq!(press(true), Ok(true));
    assert_eq!(press(true), Ok(false));
    service.send(TV_ON);
    eventually("waking up", || known(true));
    assert_eq!(press(true), Ok(false));
    eventually("the keys", || service.received().len() == 2);
    assert_eq!(service.received(), [POWER_KEY; 2]);

    // What was known before the connection broke may be wrong by now.
    *lock(&service.accepts) = false;
    service.cut();
    eventually("the end", || !remote.is_ready());
    assert!(remote.press_power(true, Duration::from_millis(50)).is_err());
    assert_eq!(service.received().len(), 2);
}

#[test]
fn only_commands_go_through_the_relay() {
    let relay = Relay::try_from("pi.lan:7000".to_owned()).unwrap();
    let own = Some(IpAddr::from([192, 168, 0, 5]));
    let on_tv = |port| vec![("127.0.0.1".into(), port), ("192.168.0.5".into(), port)];
    let pinned = Trust::Pinned(&[1]);
    assert_eq!(targets(COMMAND_PORT, pinned, None, own), on_tv(6466));
    let through = targets(COMMAND_PORT, pinned, Some(&relay), own);
    assert_eq!(through, [("pi.lan".into(), 7000)]);
    for relay in [None, Some(&relay)] {
        assert_eq!(
            targets(PAIRING_PORT, Trust::Pairing, relay, own),
            on_tv(6467)
        );
    }
    let offline = targets(PAIRING_PORT, Trust::Pairing, Some(&relay), None);
    assert_eq!(offline, [("127.0.0.1".into(), 6467)]);
}

#[test]
fn a_missing_relay_is_named_and_not_taken_for_a_missing_service() {
    let (service, remote, _dir) = paired();
    assert_eq!(remote.state()["missing_relay"], Value::Null);
    service.lacks_relay.store(true, Relaxed);
    service.cut();
    eventually("the failure", || remote.state()["status"] == "unavailable");
    assert_eq!(remote.state()["missing_relay"], RELAY);
    let error = remote
        .press_power(false, Duration::from_millis(50))
        .unwrap_err();
    assert!(error.contains(RELAY), "{error}");
    // Pairing does not need it.
    remote.start_pairing().unwrap();
    remote.cancel_pairing();

    service.lacks_relay.store(false, Relaxed);
    remote.press(key::UP).unwrap();
    assert_eq!(remote.state()["status"], "ready");
    assert_eq!(remote.state()["missing_relay"], Value::Null);
}
