//! Pictures of what is playing, as addresses for the page, best first. The page takes the next one
//! if one does not load, and after the last the icon of the app.
//!
//! The TV downloads nothing: pictures on the web are loaded by the phone.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::{Value, json};

use super::http::url_host;

/// Longer ones are hardly addresses.
const MAX_URL: usize = 2048;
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
        if is_web(uri) {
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

/// Whether the page may load it: an app may put anything there.
fn is_web(uri: &str) -> bool {
    let harmless = |c: char| c.is_ascii_graphic() && !r#""'<>\`"#.contains(c);
    let authority = uri.split_once("://").map_or("", |(_, rest)| rest);
    let authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
    (has_scheme(uri, "https") || has_scheme(uri, "http"))
        && uri.len() <= MAX_URL
        && uri.chars().all(harmless)
        && !authority.contains('@')
        && url_host(&uri.to_ascii_lowercase()).is_some()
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
            "artUris": ["content://media/1", "https://a.b/c.jpg?x=1", "https://a.b/c.jpg?x=1"],
        });
        let youtube = "https://i.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg";
        assert_eq!(
            art(media.clone()),
            ["/api/media/art?v=1f", "https://a.b/c.jpg?x=1", youtube]
        );
        let mut without = media;
        without.as_object_mut().unwrap().remove("art");
        let found = art(without);
        assert!(found[0].starts_with("/api/media/art?v="));
        assert_eq!(found[1..], ["https://a.b/c.jpg?x=1", youtube]);
        assert!(art(json!({ "package": "vlc" })).is_empty());
        let mut nothing = Value::Null;
        resolve(&mut nothing);
        assert!(nothing.is_null());
    }

    #[test]
    fn only_web_addresses_reach_the_page() {
        for good in ["https://a.b/c.jpg", "HTTP://192.168.0.5:8096/x?y=z&w=%20#1"] {
            assert_eq!(art(json!({ "artUris": [good] })), [good]);
        }
        let long = format!("https://a.b/{}", "x".repeat(MAX_URL));
        for bad in [
            "javascript:alert(1)",
            "javascript://a.b/%0aalert(1)",
            "data:image/png;base64,AA",
            "file:///data/x.png",
            "android.resource://a/1",
            "//a.b/c.jpg",
            "https://",
            "https:///c.jpg",
            "https://user:word@a.b/c.jpg",
            "https://a.b/\" onerror=\"x",
            "https://a.b/c d.jpg",
            "https://a.b/\nc.jpg",
            "",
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
