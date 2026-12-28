//! Lecture des fichiers de contrôleur de Mixxx (`.midi.xml`) choisis par l'utilisateur.
//!
//! Seules les associations directes se traduisent. Celles qui passent par un script de Mixxx sont comptées :
//! l'interface propose ensuite d'apprendre à la main ce qui manque. Aucun fichier de Mixxx, sous GPL, n'est fourni ici.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::Event;
use serde::Serialize;

use crate::action::Action as A;
use crate::mapping::{Binding, Curve, Encoder, Kind, Led, Profile, Source};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub profile: Profile,
    /// Commandes laissées de côté : confiées à un script de Mixxx, ou sans équivalent ici.
    pub skipped: usize,
}

/// Lit un profil OpenDeck (JSON) ou Mixxx (XML).
pub fn read(text: &str) -> Result<Imported, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('<') {
        mixxx(text)
    } else {
        Profile::parse(text).map(|profile| Imported { profile, skipped: 0 })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Nature {
    Button,
    Absolute { flip: bool },
    Relative { step: f32 },
}

/// Fonction équivalente à un couple « groupe, clé » de Mixxx.
fn action(group: &str, key: &str) -> Option<(A, Nature)> {
    use Nature::{Button, Relative};
    const ABS: Nature = Nature::Absolute { flip: false };
    let index = |prefix: &str, max: u8| -> Option<u8> {
        let n: u8 = group.strip_prefix(prefix)?.split(']').next()?.parse().ok()?;
        (1..=max).contains(&n).then(|| n - 1)
    };
    let part = |s: &str, prefix: &str| s.strip_prefix(prefix).and_then(|x| x.parse::<u8>().ok()).filter(|n| *n > 0);
    if let Some(deck) = index("[Channel", 4) {
        let beats = |prefix: &str, suffix: &str| -> Option<f64> {
            let x: f64 = key.strip_prefix(prefix)?.strip_suffix(suffix)?.parse().ok()?;
            (0.03..=128.0).contains(&x).then_some(x)
        };
        let hot = |suffix: &str| -> Option<u8> {
            let n: u8 = key.strip_prefix("hotcue_")?.strip_suffix(suffix)?.parse().ok()?;
            (1..=8).contains(&n).then(|| n - 1)
        };
        return Some(match key {
            "play" | "play_indicator" => (A::Play { deck }, Button),
            "cue_default" | "cue_indicator" => (A::Cue { deck }, Button),
            "beatsync" | "sync_enabled" => (A::Sync { deck }, Button),
            "sync_leader" | "sync_master" => (A::Leader { deck }, Button),
            "keylock" => (A::Keylock { deck }, Button),
            "quantize" => (A::Quantize { deck }, Button),
            "slip_enabled" => (A::Slip { deck }, Button),
            "reverse" => (A::Reverse { deck }, Button),
            "reverseroll" => (A::Censor { deck }, Button),
            "start" | "start_stop" => (A::ToStart { deck }, Button),
            "rate_set_zero" => (A::TempoReset { deck }, Button),
            "rate_temp_up" => (A::BendUp { deck }, Button),
            "rate_temp_down" => (A::BendDown { deck }, Button),
            "pfl" => (A::Pfl { deck }, Button),
            "loop_in" => (A::LoopIn { deck }, Button),
            "loop_out" => (A::LoopOut { deck }, Button),
            "reloop_toggle" | "reloop_exit" | "loop_enabled" => (A::LoopToggle { deck }, Button),
            "loop_halve" => (A::LoopHalve { deck }, Button),
            "loop_double" => (A::LoopDouble { deck }, Button),
            "beatloop_activate" => (A::LoopAuto { deck, beats: 4.0 }, Button),
            "LoadSelectedTrack" => (A::Load { deck }, Button),
            "eject" => (A::Eject { deck }, Button),
            "filterLowKill" => (A::EqKill { deck, band: 0 }, Button),
            "filterMidKill" => (A::EqKill { deck, band: 1 }, Button),
            "filterHighKill" => (A::EqKill { deck, band: 2 }, Button),
            "filterLow" => (A::Eq { deck, band: 0 }, ABS),
            "filterMid" => (A::Eq { deck, band: 1 }, ABS),
            "filterHigh" => (A::Eq { deck, band: 2 }, ABS),
            "volume" => (A::Fader { deck }, ABS),
            "pregain" => (A::Trim { deck }, ABS),
            // Chez Mixxx, zéro accélère : le curseur est lu du bas vers le haut.
            "rate" => (A::Tempo { deck }, Nature::Absolute { flip: true }),
            "jog" => (A::Jog { deck }, Relative { step: 1.0 / 128.0 }),
            _ => {
                if let Some(index) = hot("_activate").or_else(|| hot("_enabled")).or_else(|| hot("_status")) {
                    (A::Hotcue { deck, index }, Button)
                } else if let Some(index) = hot("_clear") {
                    (A::HotcueClear { deck, index }, Button)
                } else if let Some(beats) = beats("beatloop_", "_activate").or_else(|| beats("beatloop_", "_toggle")) {
                    (A::LoopAuto { deck, beats }, Button)
                } else if let Some(beats) = beats("beatlooproll_", "_activate") {
                    (A::Roll { deck, beats }, Button)
                } else if let Some(beats) = beats("beatjump_", "_forward") {
                    (A::BeatJump { deck, beats }, Button)
                } else if let Some(beats) = beats("beatjump_", "_backward") {
                    (A::BeatJump { deck, beats: -beats }, Button)
                } else {
                    return None;
                }
            }
        });
    }
    if let Some(deck) = index("[EqualizerRack1_[Channel", 4) {
        let band = part(key, "parameter").map(|n| (n, false)).or(part(key, "button_parameter").map(|n| (n, true)));
        return match band? {
            (n @ 1..=3, false) => Some((A::Eq { deck, band: n - 1 }, ABS)),
            (n @ 1..=3, true) => Some((A::EqKill { deck, band: n - 1 }, Button)),
            _ => None,
        };
    }
    if let Some(deck) = index("[QuickEffectRack1_[Channel", 4) {
        return (key == "super1").then_some((A::Filter { deck }, ABS));
    }
    if let Some(unit) = group.strip_prefix("[EffectRack1_EffectUnit") {
        let (deck, slot) = unit.trim_end_matches(']').split_once("_Effect")?;
        let (deck, slot): (u8, u8) = (deck.parse().ok()?, slot.parse().ok()?);
        if !(1..=4).contains(&deck) || !(1..=3).contains(&slot) {
            return None;
        }
        return match key {
            "enabled" => Some((A::FxToggle { deck: deck - 1, slot: slot - 1 }, Button)),
            "meta" => Some((A::FxWet { deck: deck - 1, slot: slot - 1 }, ABS)),
            _ => None,
        };
    }
    if let Some(slot) = index("[Sampler", 16) {
        return matches!(key, "cue_gotoandplay" | "cue_default" | "play" | "start_play")
            .then_some((A::Sampler { slot }, Button));
    }
    Some(match (group, key) {
        ("[Master]", "crossfader") => (A::Crossfader, ABS),
        ("[Master]", "volume" | "gain") => (A::MasterGain, ABS),
        ("[Master]", "headVolume" | "headGain") => (A::PhonesGain, ABS),
        ("[Master]", "headMix") => (A::PhonesMix, ABS),
        ("[Master]", "headSplit") => (A::SplitCue, Button),
        ("[Master]", "booth_gain") => (A::BoothGain, ABS),
        ("[Recording]", "toggle_recording") => (A::Record, Button),
        ("[AutoDJ]", "enabled") => (A::Automix, Button),
        ("[Microphone]", "talkover") => (A::Mic, Button),
        ("[Library]" | "[Playlist]", "MoveVertical" | "SelectTrackKnob" | "ScrollVertical") => {
            (A::BrowseY, Relative { step: 1.0 })
        }
        ("[Library]" | "[Playlist]", "MoveHorizontal" | "MoveFocus") => (A::BrowseX, Relative { step: 1.0 }),
        ("[Library]" | "[Playlist]", "MoveUp" | "SelectPrevTrack") => (A::BrowseUp, Button),
        ("[Library]" | "[Playlist]", "MoveDown" | "SelectNextTrack") => (A::BrowseDown, Button),
        ("[Library]" | "[Playlist]", "GoToItem" | "LoadSelectedIntoFirstStopped" | "ToggleSelectedSidebarItem") => {
            (A::BrowseEnter, Button)
        }
        _ => return None,
    })
}

fn number(s: &str) -> Option<u8> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u8::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn source(status: u8, midino: u8) -> Option<Source> {
    let channel = status & 0x0F;
    match (status & 0xF0, midino) {
        (0x80 | 0x90, n @ 0..=127) => Some(Source::Note { channel, number: n }),
        (0xB0, n @ 0..=127) => Some(Source::Cc { channel, number: n }),
        (0xE0, _) => Some(Source::PitchBend { channel }),
        _ => None,
    }
}

/// Champs d'un élément `<control>` ou `<output>`.
#[derive(Default)]
struct Item {
    text: HashMap<String, String>,
    options: Vec<String>,
}

impl Item {
    fn get(&self, k: &str) -> &str {
        self.text.get(k).map_or("", String::as_str)
    }
    fn has(&self, o: &str) -> bool {
        self.options.iter().any(|x| x == o)
    }
    fn source(&self) -> Option<Source> {
        source(number(self.get("status"))?, number(self.get("midino")).unwrap_or(0))
    }
}

fn mixxx(xml: &str) -> Result<Imported, String> {
    let bad = |e: &dyn std::fmt::Display| format!("fichier Mixxx illisible : {e}");
    if xml.len() > 2_000_000 {
        return Err("profil trop volumineux".into());
    }
    let mut r = Reader::from_str(xml);
    let (mut p, mut skipped, mut path) = (Profile::default(), 0usize, Vec::<String>::new());
    let mut item: Option<Item> = None;
    // Texte de l'élément courant : une entité comme `&amp;` le découpe en plusieurs morceaux.
    let mut text = String::new();
    let (mut root, mut controls) = (false, Vec::new());
    loop {
        let e = r.read_event().map_err(|e| bad(&e))?;
        let empty = matches!(e, Event::Empty(_));
        match e {
            Event::Start(t) | Event::Empty(t) => {
                text.clear();
                let name = t.name().as_ref().to_string();
                root |= matches!(name.as_str(), "MixxxControllerPreset" | "MixxxMIDIPreset");
                match name.as_str() {
                    "controller" => {
                        let id = t.attributes().with_checks(false).flatten().find(|a| a.key.as_ref() == "id");
                        if let Some(id) = id {
                            p.ports = port(&unescape(&id.value).map_err(|e| bad(&e))?).into_iter().collect();
                        }
                    }
                    "control" | "output" => item = Some(Item::default()),
                    _ => {
                        if path.last().is_some_and(|x| x == "options")
                            && let Some(i) = &mut item
                        {
                            i.options.push(name.to_lowercase());
                        }
                    }
                }
                if !empty {
                    if path.len() > 32 {
                        return Err(bad(&"trop imbriqué"));
                    }
                    path.push(name);
                }
            }
            Event::Text(t) => text.push_str(&t),
            Event::GeneralRef(t) => text.push_str(&unescape(&format!("&{};", &*t)).map_err(|e| bad(&e))?),
            Event::End(_) => {
                let name = path.pop().unwrap_or_default();
                let value = std::mem::take(&mut text).trim().to_string();
                match &mut item {
                    Some(i) if !value.is_empty() => {
                        i.text.insert(name.to_lowercase(), value);
                    }
                    None if name == "name" && path.iter().any(|x| x == "info") => p.name = value,
                    _ => {}
                }
                if matches!(name.as_str(), "control" | "output")
                    && let Some(i) = item.take()
                {
                    match name.as_str() {
                        "control" => controls.push(i),
                        _ => p.leds.extend(led(&i)),
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if controls.len() + p.leds.len() > 4_000 {
            return Err("profil trop long".into());
        }
    }
    if !root {
        return Err("ce fichier n'est ni un profil OpenDeck, ni un fichier de contrôleur Mixxx (.midi.xml)".into());
    }
    let fine: Vec<Source> = controls.iter().filter(|i| i.has("fourteen-bit-lsb")).filter_map(Item::source).collect();
    for i in controls.iter().filter(|i| !i.has("fourteen-bit-lsb")) {
        match binding(i, &fine) {
            // Mixxx décrit souvent l'appui et le relâchement séparément : une seule association suffit ici.
            Some(b) if !p.bindings.iter().any(|o| o.source == b.source) => p.bindings.push(b),
            Some(_) => {}
            None => skipped += 1,
        }
    }
    if p.bindings.is_empty() {
        return Err("toutes les commandes de ce fichier passent par un script de Mixxx : utilisez l'assistant".into());
    }
    if p.name.is_empty() {
        p.name = p.ports.first().cloned().unwrap_or_else(|| "Mixxx".into());
    }
    Ok(Imported { profile: p, skipped })
}

/// Mixxx garde le numéro de port dans le nom de l'appareil : « DDJ-400 MIDI 1 ».
fn port(id: &str) -> Option<String> {
    let id = crate::hub::clean_name(id);
    let short = match id.rsplit_once(" MIDI ") {
        Some((head, n)) if n.bytes().all(|b| b.is_ascii_digit()) => head.to_string(),
        _ => id,
    };
    (!short.is_empty()).then_some(short)
}

fn binding(i: &Item, fine: &[Source]) -> Option<Binding> {
    if i.has("script-binding") {
        return None;
    }
    let src = i.source()?;
    let (action, nature) = action(i.get("group"), i.get("key"))?;
    let encoder = ["rot64", "rot64inv", "rot64fast", "spread64"]
        .iter()
        .any(|o| i.has(o))
        .then_some(Encoder::Offset64)
        .or(["diff", "selectknob", "hercjog", "hercjogfast"]
            .iter()
            .any(|o| i.has(o))
            .then_some(Encoder::TwosComplement));
    let sign = if i.has("rot64inv") { -1.0 } else { 1.0 };
    let (source, kind) = match (nature, encoder) {
        (Nature::Button, _) => (src, Kind::Button { invert: i.has("invert") }),
        (Nature::Relative { step }, e) => (src, Kind::Relative { encoder: e.unwrap_or_default(), step: step * sign }),
        // Un encodeur sans fin sur le tempo se traduit ; sur un volume, non.
        (Nature::Absolute { .. }, Some(e)) => match action {
            A::Tempo { .. } => (src, Kind::Relative { encoder: e, step: 0.005 * sign }),
            _ => return None,
        },
        (Nature::Absolute { flip }, None) => {
            let kind = Kind::Absolute { curve: Curve::Linear, invert: i.has("invert") != flip, soft_takeover: true };
            match src {
                Source::Cc { channel, number }
                    if number < 32 && fine.contains(&Source::Cc { channel, number: number + 32 }) =>
                {
                    (Source::Cc14 { channel, number }, kind)
                }
                _ => (src, kind),
            }
        }
    };
    Some(Binding { source, kind, action, shift: None })
}

fn led(i: &Item) -> Option<Led> {
    let (action, nature) = action(i.get("group"), i.get("key"))?;
    let target = i.source()?;
    (nature == Nature::Button).then(|| Led {
        action,
        target,
        on: number(i.get("on")).unwrap_or(127).min(127),
        off: number(i.get("off")).unwrap_or(0).min(127),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(group: &str, key: &str, status: &str, midino: &str, options: &str) -> String {
        format!(
            "<control><group>{group}</group><key>{key}</key><status>{status}</status><midino>{midino}</midino><options>{options}</options></control>"
        )
    }

    fn file(controls: &[String]) -> String {
        format!(
            r#"<?xml version='1.0' encoding='utf-8'?>
<MixxxControllerPreset mixxxVersion="2.4" schemaVersion="1"><info><name>Essai &amp; co</name><author>Moi</author></info>
<controller id="Essai 2000 MIDI 1"><scriptfiles><file filename="a.js" functionprefix="A"/></scriptfiles>
<controls>{}</controls>
<outputs><output><group>[Channel2]</group><key>play_indicator</key><status>0x91</status><midino>0x0B</midino><on>0x7F</on><minimum>0.5</minimum></output>
<output><group>[Channel1]</group><key>VuMeter</key><status>0xB0</status><midino>0x02</midino></output></outputs></controller></MixxxControllerPreset>"#,
            controls.concat()
        )
    }

    #[test]
    fn direct_mappings_are_translated() {
        let i = read(&file(&[
            control("[Channel1]", "play", "0x90", "0x0B", "<normal/>"),
            control("[Channel1]", "play", "0x80", "0x0B", "<normal/>"),
            control("[Channel2]", "rate", "0xB1", "0x00", "<fourteen-bit-msb/>"),
            control("[Channel2]", "rate", "0xB1", "0x20", "<fourteen-bit-lsb/>"),
            control("[EqualizerRack1_[Channel2]_Effect1]", "parameter3", "0xB1", "7", "<invert/>"),
            control("[QuickEffectRack1_[Channel1]]", "super1", "0xB6", "0x17", ""),
            control("[Channel1]", "hotcue_3_activate", "0x97", "0x02", ""),
            control("[Channel1]", "beatloop_0.5_toggle", "0x97", "0x62", ""),
            control("[Playlist]", "SelectTrackKnob", "0xB6", "0x40", "<selectknob/>"),
            control("[Channel1]", "A.jogTouch", "0x90", "0x36", "<script-binding/>"),
            control("[Channel1]", "volume", "0xB0", "0x05", "<rot64/>"),
        ]))
        .unwrap();
        assert_eq!(
            (i.profile.name.as_str(), i.profile.ports.as_slice()),
            ("Essai & co", &["Essai 2000".to_string()][..])
        );
        assert_eq!(i.skipped, 2, "le script et le volume sur encodeur");
        let find = |a: A| i.profile.bindings.iter().find(|b| b.action == a).map(|b| (b.source, b.kind)).unwrap();
        assert_eq!(find(A::Play { deck: 0 }).0, Source::Note { channel: 0, number: 11 });
        let abs = |invert| Kind::Absolute { curve: Curve::Linear, invert, soft_takeover: true };
        assert_eq!(find(A::Tempo { deck: 1 }), (Source::Cc14 { channel: 1, number: 0 }, abs(true)));
        assert_eq!(find(A::Eq { deck: 1, band: 2 }), (Source::Cc { channel: 1, number: 7 }, abs(true)));
        assert_eq!(find(A::Filter { deck: 0 }).1, abs(false));
        assert_eq!(find(A::Hotcue { deck: 0, index: 2 }).0, Source::Note { channel: 7, number: 2 });
        find(A::LoopAuto { deck: 0, beats: 0.5 });
        assert!(matches!(find(A::BrowseY).1, Kind::Relative { encoder: Encoder::TwosComplement, .. }));
        assert_eq!(i.profile.bindings.len(), 7);
        assert_eq!(i.profile.leds.len(), 1);
        let json = serde_json::to_string(&i.profile).unwrap();
        assert_eq!(read(&json).unwrap().profile, i.profile);
    }

    #[test]
    fn other_files_are_refused() {
        let script = file(&[control("[Channel1]", "A.play", "0x90", "0x0B", "<script-binding/>")]);
        for bad in ["", "<html></html>", "<MixxxControllerPreset><info>", "{}x", &script] {
            assert!(read(bad).is_err(), "{bad}");
        }
        let deep = format!("<MixxxControllerPreset>{}", "<a>".repeat(100));
        assert!(read(&deep).is_err());
    }
}
