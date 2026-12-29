//! Connects the server to Android through `Remote.java`, and to the launcher's UI.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use jni::objects::{JByteArray, JString};
use jni::refs::Global;
use jni::sys::jlong;
use jni::{Env, EnvUnowned, JavaVM, bind_java_type};
use serde_json::Value;

use super::link::{Link, Service};
use super::player::PlayerControl;
use super::system::AndroidConnector;
use super::{Host, Server, Wake, auth, lock};
use crate::android::{Activity, TelkaActivity};
use crate::catalog::{Catalog, save};
use crate::config::{self, Config};
use crate::input::Action;
use crate::nav::Job;
use crate::ui::{self, with_shell};

/// Tried in this order, after the one in the config.
const YOUTUBE_APPS: &[&str] = &[
    "org.smarttube.stable",
    "org.smarttube.beta",
    "com.teamsmart.videomanager.tv",
    "com.google.android.youtube.tv",
];
const TWITCH_APPS: &[&str] = &["tv.twitch.android.app"];

bind_java_type! {
    JavaRemote => "dev.telka.Remote",
    type_map = {
        TelkaActivity => "dev.telka.TelkaActivity",
        AndroidActivity => "android.app.Activity",
    },
    constructors {
        fn new(activity: AndroidActivity),
    },
    methods {
        fn foreground() -> jboolean,
        fn start_blocked() -> JString,
        fn front() -> JString,
        fn open(urls: JString, apps: JString) -> JString,
        fn art() -> jbyte[],
        fn control(action: JString, position: jlong) -> JString,
        fn change_volume(action: JString) -> JString,
        fn state() -> JString,
        fn now() -> jlong,
        fn icon(package: JString) -> jbyte[],
        fn show_code(code: JString),
        fn awake() -> jboolean,
        fn keep_serving(),
        fn stay_running(),
        fn stop_running(),
        fn wake_by_lock() -> JString,
        fn wake_by_activity() -> JString,
    },
}

bind_java_type! { AndroidActivity => "android.app.Activity" }

static SERVER: OnceLock<Arc<Server>> = OnceLock::new();

/// Starts the server once per process. Must be called on the thread of `android_main`.
pub fn start(
    activity: &Activity,
    config: &Config,
    data_dir: &Path,
    catalog: Arc<Mutex<Catalog>>,
    player: Box<dyn PlayerControl>,
) -> Result<(), String> {
    if !config.remote.enabled || SERVER.get().is_some() {
        return Ok(());
    }
    let (remote, connector) = activity.call(|env, activity| {
        // SAFETY: TelkaActivity is an android.app.Activity.
        let base = unsafe { env.as_cast_raw::<AndroidActivity>(activity)? };
        let remote = JavaRemote::new(env, base.as_ref())?;
        Ok((
            Arc::new(env.new_global_ref(remote)?),
            AndroidConnector::new(env, data_dir.into(), config.remote.system_relay.clone())?,
        ))
    })?;
    let host = AndroidHost {
        remote: remote.clone(),
        activity: activity.clone(),
        config: config.remote.clone(),
        apps_file: data_dir.join("apps.toml"),
        catalog: catalog.clone(),
    };
    let (server, port) = Server::start(
        &config.remote,
        data_dir,
        catalog,
        Box::new(host),
        player,
        Box::new(connector),
    )?;
    println!("telka: the phone remote listens on port {port}");
    let _ = SERVER.set(server);
    activity.call(|env, _| remote.keep_serving(env))
}

/// Tells the phones that something may look different.
pub fn changed() {
    if let Some(server) = SERVER.get() {
        server.changed();
    }
}

/// The hint on the home screen for as long as no phone is paired. The address may be missing at
/// first, because the network comes up after the launcher.
pub fn address_hint(config: &config::Remote) -> Option<String> {
    let server = SERVER.get()?;
    (!server.has_devices()).then(|| address(config)).flatten()
}

fn address(config: &config::Remote) -> Option<String> {
    if config.address.is_some() {
        return config.address.clone();
    }
    own_address().map(|ip| format!("http://{ip}:{}", config.port))
}

/// This TV's address in the home network.
pub fn own_address() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing. It only picks the address that would be used.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    let usable = auth::is_local(ip) && ip != IpAddr::V4(Ipv4Addr::LOCALHOST);
    usable.then_some(ip)
}

/// `Remote` calls this on Android's main thread.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_telka_Remote_changed(_: EnvUnowned<'_>) {
    changed();
}

struct AndroidHost {
    remote: Arc<Global<JavaRemote<'static>>>,
    activity: Activity,
    config: config::Remote,
    apps_file: PathBuf,
    catalog: Arc<Mutex<Catalog>>,
}

impl AndroidHost {
    fn call<T>(
        &self,
        f: impl FnOnce(&mut Env, &JavaRemote) -> jni::errors::Result<T>,
    ) -> Result<T, String> {
        JavaVM::singleton()
            .and_then(|vm| vm.attach_current_thread(|env| f(env, self.remote.as_ref())))
            .map_err(|e| e.to_string())
    }

    /// For methods that return "" or a message for the user.
    fn act(
        &self,
        f: impl FnOnce(&mut Env, &JavaRemote) -> jni::errors::Result<String>,
    ) -> Result<(), String> {
        let message = self.call(f)?;
        message.is_empty().then_some(()).ok_or(message)
    }

    fn json(
        &self,
        f: impl FnOnce(&mut Env, &JavaRemote) -> jni::errors::Result<String>,
    ) -> Result<Value, String> {
        serde_json::from_str(&self.call(f)?).map_err(|e| e.to_string())
    }
}

/// The configured app, if any, then the usual ones. One per line, for Java.
fn candidates(configured: Option<&String>, usual: &[&str]) -> String {
    let configured = configured.map(String::as_str);
    let all: Vec<_> = configured
        .into_iter()
        .chain(usual.iter().copied())
        .collect();
    all.join("\n")
}

impl Host for AndroidHost {
    fn foreground(&self) -> bool {
        let foreground = self.call(|env, remote| remote.foreground(env));
        foreground.unwrap_or_default()
    }

    fn press(&self, action: Action, repeat: bool) -> Result<(), String> {
        slint::invoke_from_event_loop(move || ui::press(action, repeat)).map_err(|e| e.to_string())
    }

    fn show_code(&self, code: Option<&str>, paired: bool) {
        let code = code.unwrap_or_default().to_owned();
        let result = self.call(|env, remote| {
            let code = JString::new(env, &code)?;
            remote.show_code(env, code)
        });
        if let Err(error) = result {
            eprintln!("telka: {error}");
        }
        // Next to a code it also helps to add another phone.
        let shown = !paired || !code.is_empty();
        let address = shown.then(|| address(&self.config)).flatten();
        let _ = slint::invoke_from_event_loop(move || {
            with_shell(|shell| shell.show_remote(&code, address.as_deref()));
        });
    }

    fn catalog_changed(&self) -> Result<(), String> {
        let prefs = lock(&self.catalog).prefs().clone();
        save(&self.apps_file, &prefs)?;
        let activity = self.activity.clone();
        slint::invoke_from_event_loop(move || with_shell(|shell| shell.catalog_changed(activity)))
            .map_err(|e| e.to_string())
    }

    fn icon(&self, package: &str) -> Option<Vec<u8>> {
        let bytes = self.call(|env, remote| {
            let package = JString::new(env, package)?;
            let bytes: JByteArray = remote.icon(env, package)?;
            env.convert_byte_array(bytes)
        });
        bytes
            .inspect_err(|e| eprintln!("telka: no icon for {package}: {e}"))
            .ok()
            .filter(|bytes| !bytes.is_empty())
    }

    fn launch(&self, package: &str) -> Result<(), String> {
        self.act(|env, remote| remote.start_blocked(env)?.try_to_string(env))?;
        self.activity.run(&Job::App {
            title: String::new(),
            package: package.into(),
        })
    }

    fn front(&self) -> Result<(), String> {
        self.act(|env, remote| remote.front(env)?.try_to_string(env))
    }

    fn open(&self, link: &Link) -> Result<(), String> {
        let apps = match link.service {
            Service::Youtube => candidates(self.config.youtube_app.as_ref(), YOUTUBE_APPS),
            Service::Twitch => candidates(self.config.twitch_app.as_ref(), TWITCH_APPS),
        };
        self.act(|env, remote| {
            let urls = JString::new(env, link.urls.join("\n"))?;
            let apps = JString::new(env, apps)?;
            remote.open(env, urls, apps)?.try_to_string(env)
        })
    }

    fn inputs(&self) -> Result<Value, String> {
        let mut inputs = self.activity.inputs()?;
        inputs.retain(|input| !input.hidden);
        serde_json::to_value(inputs).map_err(|e| e.to_string())
    }

    fn switch_input(&self, id: &str) -> Result<(), String> {
        self.act(|env, remote| remote.start_blocked(env)?.try_to_string(env))?;
        if !self.activity.inputs()?.iter().any(|input| input.id == id) {
            return Err("The TV no longer has this input.".into());
        }
        self.activity.open_input(id)
    }

    fn awake(&self) -> bool {
        // Who asks when Android does not answer should not be told that the TV is off.
        self.call(|env, remote| remote.awake(env)).unwrap_or(true)
    }

    fn stay_running(&self, running: bool) {
        let result = self.call(|env, remote| match running {
            true => remote.stay_running(env),
            false => remote.stop_running(env),
        });
        if let Err(error) = result {
            eprintln!("telka: {error}");
        }
    }

    fn wake(&self, how: Wake) -> Result<(), String> {
        self.act(|env, remote| {
            match how {
                Wake::Lock => remote.wake_by_lock(env)?,
                Wake::Activity => remote.wake_by_activity(env)?,
            }
            .try_to_string(env)
        })
    }

    fn state(&self) -> Result<Value, String> {
        self.json(|env, remote| remote.state(env)?.try_to_string(env))
    }

    fn now(&self) -> i64 {
        self.call(|env, remote| remote.now(env)).unwrap_or_default()
    }

    fn art(&self) -> Option<Vec<u8>> {
        self.call(|env, remote| {
            let bytes: JByteArray = remote.art(env)?;
            env.convert_byte_array(bytes)
        })
        .ok()
    }

    fn control_media(&self, action: &str, position: i64) -> Result<(), String> {
        self.act(|env, remote| {
            let action = JString::new(env, action)?;
            remote
                .control(env, action, position as jlong)?
                .try_to_string(env)
        })
    }

    fn change_volume(&self, action: &str) -> Result<(), String> {
        self.act(|env, remote| {
            let action = JString::new(env, action)?;
            remote.change_volume(env, action)?.try_to_string(env)
        })
    }
}
