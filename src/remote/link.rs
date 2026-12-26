//! Recognizing pasted links to YouTube and Twitch.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Youtube,
    Twitch,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Link {
    pub service: Service,
    /// The same thing written in different ways, best first. Apps differ in what they accept.
    pub urls: Vec<String>,
}

/// Finds a link in `text`, which may hold more: phones share "Look at this https://…".
pub fn parse(text: &str) -> Option<Link> {
    text.split_whitespace().find_map(parse_url)
}

fn parse_url(word: &str) -> Option<Link> {
    let lower = word.to_ascii_lowercase();
    let rest = ["https://", "http://"]
        .iter()
        .find(|scheme| lower.starts_with(**scheme))
        .map_or(word, |scheme| &word[scheme.len()..]);
    let rest = rest.split('#').next()?;
    let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let host = host.to_ascii_lowercase();
    let host = ["www.", "m.", "music."]
        .iter()
        .find_map(|prefix| host.strip_prefix(prefix))
        .unwrap_or(&host);
    let mut path = path.split('/').filter(|part| !part.is_empty());
    let (first, second) = (path.next(), path.next());
    let query = |name: &str| {
        let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        pairs
            .find(|(key, value)| *key == name && is_id(value))
            .map(|(_, value)| value)
    };
    match host {
        "youtube.com" => match (first?, second) {
            ("watch", _) => youtube_video(query("v")?, &query),
            ("shorts" | "live" | "embed", Some(id)) => youtube_video(id, &query),
            ("playlist", _) => Some(youtube(format!("playlist?list={}", query("list")?))),
            (handle, _) if handle.starts_with('@') && is_id(&handle[1..]) => {
                Some(youtube(handle.into()))
            }
            (kind @ ("channel" | "c" | "user"), Some(id)) if is_id(id) => {
                Some(youtube(format!("{kind}/{id}")))
            }
            _ => None,
        },
        "youtu.be" => youtube_video(first?, &query),
        "twitch.tv" => match (first?, second) {
            ("videos", Some(id)) if is_id(id) => Some(twitch(
                format!("videos/{id}"),
                format!("twitch://video/{id}"),
            )),
            (channel, None) if is_id(channel) => {
                Some(twitch(channel.into(), format!("twitch://stream/{channel}")))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Also keeps anything unexpected out of the URL that is given to an app.
fn is_id(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    !text.is_empty() && text.len() <= 100 && text.chars().all(allowed)
}

fn youtube(path: String) -> Link {
    Link {
        service: Service::Youtube,
        urls: vec![format!("https://www.youtube.com/{path}")],
    }
}

fn youtube_video<'a>(id: &str, query: &impl Fn(&str) -> Option<&'a str>) -> Option<Link> {
    if !is_id(id) {
        return None;
    }
    let mut path = format!("watch?v={id}");
    for name in ["list", "t"] {
        if let Some(value) = query(name) {
            path.push_str(&format!("&{name}={value}"));
        }
    }
    Some(youtube(path))
}

fn twitch(path: String, app_url: String) -> Link {
    Link {
        service: Service::Twitch,
        urls: vec![format!("https://www.twitch.tv/{path}"), app_url],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first_url(text: &str) -> Option<String> {
        parse(text).map(|link| link.urls[0].clone())
    }

    #[test]
    fn normalizes_youtube_links() {
        let video = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
        for text in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "youtube.com/watch?app=desktop&v=dQw4w9WgXcQ#x",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "HTTPS://m.youtube.com/shorts/dQw4w9WgXcQ",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            "Look at this: https://youtube.com/live/dQw4w9WgXcQ?feature=share",
        ] {
            assert_eq!(first_url(text).as_deref(), Some(video), "{text}");
        }
        assert_eq!(
            first_url("https://youtu.be/dQw4w9WgXcQ?t=42&list=PL1").as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PL1&t=42")
        );
        assert_eq!(
            first_url("https://www.youtube.com/@veritasium/videos").as_deref(),
            Some("https://www.youtube.com/@veritasium")
        );
    }

    #[test]
    fn offers_two_urls_for_twitch() {
        let link = parse("https://www.twitch.tv/some_channel").unwrap();
        assert_eq!(link.service, Service::Twitch);
        assert_eq!(
            link.urls,
            [
                "https://www.twitch.tv/some_channel",
                "twitch://stream/some_channel"
            ]
        );
        let video = parse("m.twitch.tv/videos/123").unwrap();
        assert_eq!(video.urls[1], "twitch://video/123");
    }

    #[test]
    fn rejects_everything_else() {
        for text in [
            "",
            "hello",
            "https://example.com/watch?v=x",
            "https://youtube.com.evil.com/watch?v=x",
            "https://evil.com@youtube.com/watch?v=x",
            "https://www.youtube.com/",
            "https://www.youtube.com/watch?v=",
            "https://www.youtube.com/watch?v=a%0Ab",
            "javascript:alert(1)",
            "intent://youtube.com/watch?v=x",
            "https://twitch.tv/directory/category/chess",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
