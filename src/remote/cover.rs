//! Pictures of what is playing, as addresses for the page, best first. The page takes the next one
//! if one does not load, and after the last the icon of the app.
//!
//! The TV downloads nothing: pictures on the web are loaded by the phone.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

/// Longer ones are hardly addresses.
const MAX_URL: usize = 2048;
/// Last labels of names that exist only inside a network.
const PRIVATE_DOMAINS: &[&str] = &[
    "arpa",
    "corp",
    "home",
    "internal",
    "intranet",
    "lan",
    "local",
    "localdomain",
    "localhost",
    "private",
];
/// Apps whose media ids are those of YouTube. A name that ends in a dot stands for all that follow.
const YOUTUBE_CLIENTS: &[&str] = &[
    "org.smarttube.",
    "com.liskovsoft.",
    "com.teamsmart.videomanager.tv",
    "com.google.android.youtube.tv",
    "com.google.android.youtube",
];

/// Replaces what the media session offers, `art`, `artUris` and `mediaId`, with the list `art`.
pub fn resolve(media: &mut Value) {
    let Some(fields) = media.as_object_mut() else {
        return;
    };
    let bitmap = fields.remove("art");
    let uris = fields.remove("artUris").unwrap_or_default();
    let id = fields.remove("mediaId").unwrap_or_default();
    let package = fields.get("package").and_then(Value::as_str);

    let mut found: Vec<String> = Vec::new();
    let mut add = |url: String| {
        if !found.contains(&url) {
            found.push(url);
        }
    };
    let bitmap = bitmap.as_ref().and_then(Value::as_str);
    if let Some(version) = bitmap {
        add(format!("/api/media/art?v={version}"));
    }
    let uris = uris.as_array().map(Vec::as_slice).unwrap_or_default();
    for uri in uris.iter().filter_map(Value::as_str) {
        if is_public(uri) {
            add(uri.into());
        } else if bitmap.is_none() && has_scheme(uri, "content") {
            // The TV serves the first of these that opens. The version only has to differ.
            let mut hasher = DefaultHasher::new();
            uri.hash(&mut hasher);
            add(format!("/api/media/art?v={:x}", hasher.finish()));
        }
    }
    if let (Some(package), Some(id)) = (package, id.as_str())
        && is_youtube(package)
        && is_video_id(id)
    {
        // Unlike hqdefault, this one has no black bars.
        add(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"));
    }
    fields.insert("art".into(), json!(found));
}

fn has_scheme(uri: &str, scheme: &str) -> bool {
    uri.split_once("://")
        .is_some_and(|(found, _)| found.eq_ignore_ascii_case(scheme))
}

/// Whether the phone may load it. Any app on the TV can put an address there, and must not make the
/// phone send requests into the home network. Only the name can be judged here: one on the internet
/// may still lead to a private address.
fn is_public(uri: &str) -> bool {
    let harmless = |c: char| c.is_ascii_graphic() && !r#""'<>\`"#.contains(c);
    let Some((_, rest)) = uri.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    has_scheme(uri, "https")
        && uri.len() <= MAX_URL
        && uri.chars().all(harmless)
        && is_public_name(authority.strip_suffix(":443").unwrap_or(authority))
}

/// A user, a port, an IPv6 address or an escape would need characters that no label has. In an IPv4
/// address, however it is written, the last label has a digit.
fn is_public_name(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    let is_label = |label: &str| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let Some((name, top)) = host.rsplit_once('.') else {
        return false;
    };
    name.split('.').all(is_label)
        && (top.starts_with("xn--") && is_label(top)
            || top.len() > 1 && top.bytes().all(|b| b.is_ascii_lowercase()))
        && !PRIVATE_DOMAINS.contains(&top)
        && host != "fritz.box"
        && !host.ends_with(".fritz.box")
}

fn is_youtube(package: &str) -> bool {
    YOUTUBE_CLIENTS
        .iter()
        .any(|client| match client.ends_with('.') {
            true => package.starts_with(client),
            false => package == *client,
        })
}

fn is_video_id(id: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    id.len() == 11 && id.bytes().all(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(mut media: Value) -> Vec<String> {
        resolve(&mut media);
        assert!(media.get("artUris").is_none() && media.get("mediaId").is_none());
        serde_json::from_value(media["art"].clone()).unwrap()
    }

    #[test]
    fn the_best_picture_comes_first() {
        let media = json!({
            "package": "org.smarttube.stable", "art": "1f", "mediaId": "dQw4w9WgXcQ",
            "artUris": ["content://media/1", "https://a.example/c.jpg?x=1", "https://a.example/c.jpg?x=1"],
        });
        let youtube = "https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg";
        assert_eq!(
            art(media.clone()),
            [
                "/api/media/art?v=1f",
                "https://a.example/c.jpg?x=1",
                youtube
            ]
        );
        let mut without = media;
        without.as_object_mut().unwrap().remove("art");
        let found = art(without);
        assert!(found[0].starts_with("/api/media/art?v="));
        assert_eq!(found[1..], ["https://a.example/c.jpg?x=1", youtube]);
        assert!(art(json!({ "package": "vlc" })).is_empty());
        let mut nothing = Value::Null;
        resolve(&mut nothing);
        assert!(nothing.is_null());
    }

    #[test]
    fn only_public_addresses_reach_the_page() {
        for good in [
            "https://a.example/c.jpg",
            "HTTPS://I.Scdn.co/image/ab67?y=z&w=%20#1",
            "https://a.example:443/c.jpg",
            "https://a.xn--p1ai/c.jpg",
            "https://a.example?at=user@home",
        ] {
            assert_eq!(art(json!({ "artUris": [good] })), [good]);
        }
        let long = format!("https://a.example/{}", "x".repeat(MAX_URL));
        for bad in [
            // Other schemes, and what is no address at all.
            "http://a.example/c.jpg",
            "javascript:alert(1)",
            "javascript://a.example/%0aalert(1)",
            "data:image/png;base64,AA",
            "file:///data/x.png",
            "android.resource://a/1",
            "//a.example/c.jpg",
            "https:a.example/c.jpg",
            "https://",
            "https:///c.jpg",
            "",
            // IP addresses in every notation that browsers know.
            "https://192.168.0.1/",
            "https://127.1/",
            "https://2130706433/",
            "https://0x7f000001/",
            "https://0x7f.0.0.0x1/",
            "https://0300.0250.0.01/",
            "https://192.168.0.1./",
            "https://[::1]/",
            "https://[::ffff:192.168.0.1]/",
            "https://[fe80::1%25en0]/",
            "https://%31%32%37.0.0.1/",
            "https://\u{ff11}27.0.0.1/",
            // Names inside a network.
            "https://localhost/",
            "https://LOCALHOST./",
            "https://a.localhost/",
            "https://router/",
            "https://tv.local/",
            "https://tv.LAN/",
            "https://tv.lan./",
            "https://nas.home/",
            "https://nas.home.arpa/",
            "https://a.internal/",
            "https://fritz.box/",
            "https://nas.fritz.box/",
            // Users, ports and tricks.
            "https://user:word@a.example/c.jpg",
            "https://a.example@192.168.0.1/",
            "https://a.example:8443/",
            "https://a.example:80/",
            "https://a.example:/",
            "https://a..example/",
            "https://.example/",
            "https://a.example\\@192.168.0.1/",
            "https://a.example/\" onerror=\"x",
            "https://a.example/c d.jpg",
            "https://a.example/\nc.jpg",
            &long,
        ] {
            assert!(art(json!({ "artUris": [bad] })).is_empty(), "{bad}");
        }
    }

    #[test]
    fn a_video_id_is_not_guessed() {
        let has =
            |package: &str, id: &str| !art(json!({ "package": package, "mediaId": id })).is_empty();
        for package in [
            "org.smarttube.beta",
            "com.liskovsoft.smarttubetv.beta",
            "com.google.android.youtube.tv",
        ] {
            assert!(has(package, "a-B_c1234Z9"), "{package}");
        }
        assert!(!has("com.spotify.tv.android", "a-B_c1234Z9"));
        assert!(!has("com.google.android.youtube.tvmusic", "a-B_c1234Z9"));
        for id in [
            "",
            "a-B_c1234Z",
            "a-B_c1234Z99",
            "a-B_c1234Z/",
            "Pistácie12",
        ] {
            assert!(!has("org.smarttube.stable", id), "{id}");
        }
    }
}
