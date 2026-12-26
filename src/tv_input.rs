//! The TV's inputs, and finding the one that an `input` tile means.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Input {
    pub id: String,
    /// The name of the connected device if the TV knows it through HDMI-CEC, else of the port.
    pub label: String,
    pub hdmi: bool,
    /// For a CEC device, the ID of the port that it is connected to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// "connected", "standby", "disconnected" or "unknown". Only fresh when just listed.
    #[serde(default)]
    pub state: String,
    /// The TV's own settings hide it. A tile can open it anyway.
    #[serde(default, skip_serializing)]
    pub hidden: bool,
}

impl Input {
    /// Reads a line of `TvInputs.list`: ID, "hdmi" or nothing, label, parent, state, "hidden" or
    /// nothing. The last three are optional.
    pub fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        Some(Self {
            id: parts.next()?.into(),
            hdmi: parts.next()? == "hdmi",
            label: parts.next()?.trim().into(),
            parent: parts.next().filter(|id| !id.is_empty()).map(Into::into),
            state: parts.next().unwrap_or_default().into(),
            hidden: parts.next() == Some("hidden"),
        })
    }

    /// Android names the input of a CEC device `…/HDMI` plus its physical address as four hex
    /// digits, of which the first is the port, and its logical address as two.
    fn cec_port(&self) -> Option<u32> {
        let address = self.id.rsplit_once("/HDMI")?.1;
        (address.len() == 6).then(|| address.chars().next()?.to_digit(16))?
    }

    /// Android names the input of a port itself `…/HW` plus a number that rises with the port.
    fn hardware_number(&self) -> Option<u32> {
        self.id.rsplit_once("/HW")?.1.parse().ok()
    }
}

/// The configured ID, else the input labelled like the tile, else the HDMI port. A console's own
/// input can be missing until the TV has seen it switched on, but its port is always there.
pub fn choose<'a>(
    inputs: &'a [Input],
    id: Option<&str>,
    title: &str,
    port: Option<u8>,
) -> Option<&'a Input> {
    let by_id = || inputs.iter().find(|input| Some(input.id.as_str()) == id);
    let title = title.to_lowercase();
    let by_label = || {
        let mut inputs = inputs.iter();
        inputs.find(|input| input.label.to_lowercase() == title)
    };
    let by_port = || {
        let port = u32::from(port?);
        let mut ports: Vec<_> = inputs
            .iter()
            .filter(|input| input.hdmi)
            .filter_map(|input| Some((input.hardware_number()?, input)))
            .collect();
        ports.sort_by_key(|(number, _)| *number);
        let nth = ports.get(port.checked_sub(1)? as usize);
        nth.map(|(_, input)| *input)
            .or_else(|| inputs.iter().find(|input| input.cec_port() == Some(port)))
    };
    by_id().or_else(by_label).or_else(by_port)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVICE: &str = "com.mediatek.tvinput/.hdmi.HDMIInputService";

    fn inputs() -> Vec<Input> {
        [
            "x/.tuner.TunerInputService/HW0\t\tTV".into(),
            format!("{SERVICE}/HW10\thdmi\tHDMI 3"),
            format!("{SERVICE}/HW5\thdmi\tHDMI 1"),
            format!("{SERVICE}/HW6\thdmi\tHDMI 2"),
            format!("{SERVICE}/HDMI100004\thdmi\tPlayStation 5"),
        ]
        .iter()
        .map(|line| Input::parse(line).unwrap())
        .collect()
    }

    fn chosen(inputs: &[Input], id: Option<&str>, title: &str, port: Option<u8>) -> String {
        let input = choose(inputs, id, title, port);
        input.map_or(String::new(), |i| {
            i.id.rsplit_once('/').unwrap().1.to_owned()
        })
    }

    #[test]
    fn prefers_the_id_then_the_label_then_the_port() {
        let mut inputs = inputs();
        let id = format!("{SERVICE}/HDMI100004");
        assert_eq!(chosen(&inputs, Some(&id), "Console", None), "HDMI100004");
        assert_eq!(
            chosen(&inputs, Some("gone"), "playstation 5", Some(1)),
            "HDMI100004"
        );
        assert_eq!(chosen(&inputs, None, "Box", Some(3)), "HW10");
        // The console is off and unknown to the TV.
        inputs.pop();
        assert_eq!(chosen(&inputs, Some(&id), "PlayStation 5", Some(1)), "HW5");
        assert_eq!(chosen(&inputs, Some(&id), "PlayStation 5", None), "");
        assert_eq!(chosen(&inputs, None, "Box", Some(0)), "");
        assert_eq!(chosen(&inputs, None, "Box", Some(9)), "");
    }

    #[test]
    fn reads_what_the_phone_remote_shows() {
        let input = Input::parse("a/HDMI100004\thdmi\tPS5\ta/HW5\tstandby\t").unwrap();
        let json = serde_json::to_value(&input).unwrap();
        let expected = serde_json::json!({
            "id": "a/HDMI100004", "label": "PS5", "hdmi": true, "parent": "a/HW5", "state": "standby",
        });
        assert_eq!(json, expected);
        let port = Input::parse("a/HW5\thdmi\tHDMI 1\t\tconnected\thidden").unwrap();
        assert_eq!((port.parent, port.hidden), (None, true));
        // As saved by a version that knew less about inputs.
        let old: Input = toml::from_str("id = 'a'\nlabel = 'b'\nhdmi = true").unwrap();
        assert_eq!(old.state, "");
    }

    #[test]
    fn finds_a_device_when_ports_are_not_listed() {
        let inputs = [Input::parse("a/b/HDMI200004\thdmi\tBox").unwrap()];
        assert_eq!(chosen(&inputs, None, "Console", Some(2)), "HDMI200004");
        assert_eq!(chosen(&inputs, None, "Console", Some(1)), "");
        assert_eq!(Input::parse("nonsense"), None);
    }
}
