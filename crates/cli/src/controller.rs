//! Contrôleurs depuis le terminal : écouter ce qui est branché, jouer un scénario sur le contrôleur virtuel.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use clap::Subcommand;
use opendeck_core::api::Request;
use opendeck_core::{App, Options, Paths};
use opendeck_hardware::hub::{Hub, HubCmd, HwEvent, SimTransport};
use opendeck_hardware::mk2::{SimInput, layout};
use serde_json::{Value, json};

use crate::{Out, Res, STOP, text};

#[derive(Subcommand)]
pub enum Cmd {
    /// Liste les modèles reconnus sans réglage.
    Models,
    /// Liste les commandes du contrôleur virtuel et leurs identifiants.
    Controls,
    /// Joue des gestes sur le contrôleur virtuel et montre l'état du moteur après chacun.
    ///
    /// Gestes : `a.play` (appui bref), `a.cue+` (enfonce), `a.cue-` (relâche), `crossfader=0` (0 à 255),
    /// `a.jog~-20` (crans), `@500` (attend 500 ms), `load:0:12` (charge le morceau 12 sur le deck 1).
    Simulate {
        #[arg(required = true)]
        gestures: Vec<String>,
        /// Utilise le protocole MIDI au lieu du HID.
        #[arg(long)]
        midi: bool,
    },
    /// Affiche ce que les contrôleurs branchés envoient, et ce que l'application en comprend (Ctrl+C pour arrêter).
    Monitor {
        /// S'arrête tout seul après ce délai, en secondes.
        #[arg(long)]
        seconds: Option<u64>,
    },
}

enum Step {
    Input(Vec<SimInput>),
    Wait(u64),
    Load(u8, i64),
}

fn parse(g: &str) -> Res<Step> {
    let bad = || format!("geste incompris : {g}");
    if let Some(ms) = g.strip_prefix('@') {
        return Ok(Step::Wait(ms.parse::<u64>().map_err(|_| bad())?.min(60_000)));
    }
    if let Some(r) = g.strip_prefix("load:") {
        let (d, id) = r.split_once(':').ok_or_else(bad)?;
        return Ok(Step::Load(d.parse().map_err(|_| bad())?, id.parse().map_err(|_| bad())?));
    }
    let button = |id: &str, down| SimInput::Button { id: id.into(), down };
    let step = if let Some((id, v)) = g.split_once('=') {
        vec![SimInput::Absolute { id: id.into(), value: v.parse().map_err(|_| bad())? }]
    } else if let Some((id, v)) = g.split_once('~') {
        vec![SimInput::Relative { id: id.into(), ticks: v.parse().map_err(|_| bad())? }]
    } else if let Some(id) = g.strip_suffix('+') {
        vec![button(id, true)]
    } else if let Some(id) = g.strip_suffix('-') {
        vec![button(id, false)]
    } else {
        vec![button(g, true), button(g, false)]
    };
    for i in &step {
        let (SimInput::Button { id, .. } | SimInput::Absolute { id, .. } | SimInput::Relative { id, .. }) = i;
        if layout().control(id).is_none() {
            return Err(format!("commande inconnue : {id} (voir `opendeck-cli controller controls`)"));
        }
    }
    Ok(Step::Input(step))
}

fn summary(app: &App) -> Value {
    let s = app.engine.state();
    let decks: Vec<Value> = s
        .decks
        .iter()
        .map(|d| {
            json!({ "loaded": d.load_id > 0, "playing": d.playing, "position": (d.position * 1_000.0).round() / 1_000.0, "bpm": d.bpm,
                "tempo": d.tempo, "sync": d.sync, "keylock": d.keylock, "loop": d.loop_active, "fader": d.fader, "eq": d.eq, "pfl": d.pfl })
        })
        .collect();
    json!({ "decks": decks, "crossfader": s.crossfader, "phonesMix": s.phones_mix, "splitCue": s.split_cue })
}

fn diff(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => y.iter().for_each(|(k, v)| {
            let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
            diff(&x[k], v, &p, out);
        }),
        (Value::Array(x), Value::Array(y)) => {
            y.iter().enumerate().for_each(|(i, v)| diff(&x[i], v, &format!("{path}[{}]", i + 1), out))
        }
        (a, b) if a != b => out.push(format!("{path} = {b}")),
        _ => {}
    }
}

fn simulate(gestures: &[String], midi: bool, p: &Paths, out: &Out) -> Res {
    let steps: Vec<Step> = gestures.iter().map(|g| parse(g)).collect::<Res<_>>()?;
    let app = App::start(
        p.clone(),
        Options { virtual_audio: true, volatile_secrets: true, batch: true, ..Default::default() },
    )?;
    let t = if midi { SimTransport::Midi } else { SimTransport::Hid };
    app.attach_controllers();
    app.call(Request::HwSimulator { transport: Some(t) })?;
    std::thread::sleep(Duration::from_millis(100));
    let mut all = vec![];
    let mut last = summary(&app);
    for (g, s) in gestures.iter().zip(steps) {
        match s {
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
            Step::Load(deck, id) => {
                app.call(Request::Load { deck, id, play: false })?;
                std::thread::sleep(Duration::from_millis(300));
            }
            Step::Input(v) => {
                for input in v {
                    app.call(Request::HwSim { input })?;
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(40));
        let now = summary(&app);
        let mut changes = vec![];
        diff(&last, &now, "", &mut changes);
        // La position avance d'elle-même : elle n'est montrée que si elle est seule à changer.
        if changes.len() > 1 {
            changes.retain(|c| !c.contains(".position"));
        }
        all.push(json!({ "gesture": g, "changes": changes }));
        last = now;
    }
    app.shutdown();
    out.show(&json!({ "steps": all, "state": last }), || {
        all.iter()
            .map(|s| {
                let c: Vec<&str> = s["changes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                format!(
                    "{:<16} {}",
                    s["gesture"].as_str().unwrap_or(""),
                    if c.is_empty() { "(rien)".into() } else { c.join(", ") }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(())
}

fn monitor(seconds: Option<u64>) -> Res {
    if !cfg!(feature = "hardware") {
        return Err("cette version a été compilée sans accès aux contrôleurs".into());
    }
    let mut seen: HashMap<String, bool> = HashMap::new();
    let hub = Hub::start(Arc::new(()), move |e| match e {
        HwEvent::Devices(d) => {
            for x in d {
                let state = match &x.problem {
                    Some(p) => p.clone(),
                    None => "connecté".into(),
                };
                if seen.insert(format!("{} [{}] {state}", x.name, x.transport), true).is_none() {
                    println!("{} [{}] : {state}", x.name, x.transport);
                }
            }
        }
        HwEvent::Monitor(m) => {
            if m.hidden > 0 {
                println!("… {} messages de plus", m.hidden);
            }
            for l in &m.lines {
                let hex: Vec<String> = l.bytes.iter().map(|b| format!("{b:02x}")).collect();
                println!("{} > {}", l.device, hex.join(" "));
            }
        }
        HwEvent::Action(a) => println!("  {}", serde_json::to_string(&a).unwrap_or_default()),
        _ => {}
    })
    .map_err(text)?;
    hub.send(HubCmd::Monitor(true));
    println!("Manipulez le contrôleur. Ctrl+C pour arrêter.");
    let end = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    while !STOP.load(Ordering::Relaxed) && end.is_none_or(|e| Instant::now() < e) {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub fn run(c: Cmd, p: &Paths, out: &Out) -> Res {
    match c {
        Cmd::Models => {
            let v = opendeck_hardware::builtin::recognised();
            let rows: Vec<Value> = v.iter().map(|(maker, name)| json!({ "maker": maker, "name": name })).collect();
            out.show(&json!(rows), || v.iter().map(|(m, n)| format!("{m} {n}")).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
        Cmd::Controls => {
            let v: Vec<Value> = layout().controls.iter().map(|c| json!({ "id": c.id, "kind": c.kind })).collect();
            out.show(&json!(v), || {
                v.iter()
                    .map(|c| format!("{:<16} {}", c["id"].as_str().unwrap_or(""), c["kind"].as_str().unwrap_or("")))
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(())
        }
        Cmd::Simulate { gestures, midi } => simulate(&gestures, midi, p, out),
        Cmd::Monitor { seconds } => monitor(seconds),
    }
}
