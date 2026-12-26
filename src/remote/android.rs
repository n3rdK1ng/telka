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
use super::{Host, Server, auth, lock};
use crate::android::{Activity, HearthActivity};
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
/// Apps that show TV inputs. Others are found by asking Android.
const INPUT_APPS: &[&str] = &["com.smartdevice.livetv"];

bind_java_type! {
    JavaRemote => "dev.hearth.Remote",
    type_map = {
        HearthActivity => "dev.hearth.HearthActivity",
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
        fn inputs() -> JString,
        fn switch_input(id: JString, apps: JString) -> JString,
        fn art() -> jbyte[],
        fn control(action: JString, position: jlong) -> JString,
        fn change_volume(action: JString) -> JString,
        fn state() -> JString,
        fn now() -> jlong,
        fn icon(package: JString) -> jbyte[],
        fn show_code(code: JString),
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
    let remote = activity.call(|env, activity| {
        // SAFETY: HearthActivity is an android.app.Activity.
        let base = unsafe { env.as_cast_raw::<AndroidActivity>(activity)? };
        let remote = JavaRemote::new(env, base.as_ref())?;
        env.new_global_ref(remote)
    })?;
    let host = AndroidHost {
        remote,
        activity: activity.clone(),
        config: config.remote.clone(),
        apps_file: data_dir.join("apps.toml"),
        catalog: catalog.clone(),
    };
    let devices_file: PathBuf = data_dir.join("devices.toml");
    let (server, port) = Server::start(
        config.remote.port,
        devices_file,
        catalog,
        Box::new(host),
        player,
    )?;
    println!("hearth: the phone remote listens on port {port}");
    let _ = SERVER.set(server);
    Ok(())
}

/// Tells the phones that something may look different.
pub fn changed() {
    if let Some(server) = SERVER.get() {
        server.changed();
    }
}

/// The hint on the home screen for as long as no phone is paired. The address may be missing at
/// first, because the network comes up after the launcher.
pub fn address_hint(port: u16) -> Option<String> {
    let server = SERVER.get()?;
    (!server.has_devices()).then(|| address(port)).flatten()
}

fn address(port: u16) -> Option<String> {
    // Connecting a UDP socket sends nothing. It only picks the address that would be used.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    let usable = auth::is_local(ip) && ip != IpAddr::V4(Ipv4Addr::LOCALHOST);
    usable.then(|| format!("http://{ip}:{port}"))
}

/// `Remote` calls this on Android's main thread.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_hearth_Remote_changed(_: EnvUnowned<'_>) {
    changed();
}

struct AndroidHost {
    remote: Global<JavaRemote<'static>>,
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
    fn press(&self, action: Action) -> Result<(), String> {
        if !self.call(|env, remote| remote.foreground(env))? {
            return match action {
                Action::Home => self.front(),
                _ => Err("Another app is on screen. The pad only moves hearth.".into()),
            };
        }
        slint::invoke_from_event_loop(move || ui::press(action)).map_err(|e| e.to_string())
    }

    fn show_code(&self, code: Option<&str>, paired: bool) {
        let code = code.unwrap_or_default().to_owned();
        let result = self.call(|env, remote| {
            let code = JString::new(env, &code)?;
            remote.show_code(env, code)
        });
        if let Err(error) = result {
            eprintln!("hearth: {error}");
        }
        let address = if paired {
            None
        } else {
            address(self.config.port)
        };
        let _ = slint::invoke_from_event_loop(move || {
            with_shell(|shell| shell.show_remote(&code, address.as_deref()));
        });
    }

    fn catalog_changed(&self) -> Result<(), String> {
        let prefs = lock(&self.catalog).prefs().clone();
        save(&self.apps_file, &prefs)?;
        let activity = self.activity.clone();
        slint::invoke_from_event_loop(move || with_shell(|shell| shell.show_apps(activity)))
            .map_err(|e| e.to_string())
    }

    fn icon(&self, package: &str) -> Option<Vec<u8>> {
        let bytes = self.call(|env, remote| {
            let package = JString::new(env, package)?;
            let bytes: JByteArray = remote.icon(env, package)?;
            env.convert_byte_array(bytes)
        });
        bytes
            .inspect_err(|e| eprintln!("hearth: no icon for {package}: {e}"))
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
        self.json(|env, remote| remote.inputs(env)?.try_to_string(env))
    }

    fn switch_input(&self, id: &str) -> Result<(), String> {
        let apps = candidates(self.config.input_app.as_ref(), INPUT_APPS);
        self.act(|env, remote| {
            let id = JString::new(env, id)?;
            let apps = JString::new(env, apps)?;
            remote.switch_input(env, id, apps)?.try_to_string(env)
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
