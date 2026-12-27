//! Scripts de profil en Rhai, sans accès au système : ni fichiers, ni réseau, ni horloge.
//!
//! Un script définit `fn midi(status, number, value, shift)` et renvoie une liste d'actions, par
//! exemple `[#{action: "play", deck: 0, kind: "press"}]`, ou `()` pour laisser faire le profil.

use rhai::{AST, Dynamic, Engine, Scope};
use serde::Deserialize;

use crate::action::{Action, ActionEvent, Value};
use crate::mapping::MidiMsg;

pub struct Script {
    engine: Engine,
    ast: AST,
    scope: Scope<'static>,
}

#[derive(Deserialize)]
struct Emitted {
    #[serde(flatten)]
    action: Action,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    value: Option<f64>,
}

impl Script {
    pub fn compile(src: &str) -> Result<Self, String> {
        if src.len() > 200_000 {
            return Err("script trop long".into());
        }
        let mut engine = Engine::new();
        // Garde-fous : un script ne peut ni boucler sans fin ni épuiser la mémoire.
        engine.set_max_operations(200_000);
        engine.set_max_call_levels(24);
        engine.set_max_expr_depths(48, 32);
        engine.set_max_string_size(10_000);
        engine.set_max_array_size(1_000);
        engine.set_max_map_size(1_000);
        engine.disable_symbol("eval");
        engine.disable_symbol("import");
        engine.on_print(|s| tracing::debug!(script = %s.chars().take(200).collect::<String>()));
        engine.on_debug(|_, _, _| {});
        let ast = engine.compile(src).map_err(|e| format!("script : {e}"))?;
        if !ast.iter_functions().any(|f| f.name == "midi" && f.params.len() == 4) {
            return Err("script : fonction `midi(status, number, value, shift)` absente".into());
        }
        let mut scope = Scope::new();
        // `state` conserve les données du script d'un message à l'autre.
        scope.push("state", rhai::Map::new());
        Ok(Self { engine, ast, scope })
    }

    /// Renvoie les actions et si le script a pris le message en charge.
    pub fn midi(&mut self, m: MidiMsg, shift: bool) -> Result<(Vec<ActionEvent>, bool), String> {
        let state = self.scope.get_value::<rhai::Map>("state").unwrap_or_default();
        let mut this = Dynamic::from_map(state);
        let opt = rhai::CallFnOptions::new().eval_ast(false).bind_this_ptr(&mut this);
        let r: Dynamic = self
            .engine
            .call_fn_with_options(
                opt,
                &mut self.scope,
                &self.ast,
                "midi",
                (m.status as i64, m.d1 as i64, m.d2 as i64, shift),
            )
            .map_err(|e| e.to_string())?;
        if let Some(s) = this.try_cast::<rhai::Map>() {
            self.scope.set_value("state", s);
        }
        if r.is_unit() {
            return Ok((vec![], false));
        }
        let list: Vec<Emitted> = rhai::serde::from_dynamic(&r).map_err(|e| e.to_string())?;
        let ev = list
            .into_iter()
            .take(64)
            .map(|e| {
                let v = e.value.unwrap_or(0.0) as f32;
                let v = if v.is_finite() { v } else { 0.0 };
                let value = match e.kind.as_deref() {
                    Some("release") => Value::Release,
                    Some("abs") => Value::Abs(v.clamp(0.0, 1.0)),
                    Some("rel") => Value::Rel(v),
                    _ => Value::Press,
                };
                ActionEvent::new(e.action, value)
            })
            .collect();
        Ok((ev, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: MidiMsg = MidiMsg { status: 0x90, d1: 5, d2: 127 };

    #[test]
    fn scripts_emit_actions_and_keep_state() {
        let src = r#"
            fn midi(status, number, value, shift) {
                if number != 5 { return (); }
                if this.n == () { this.n = 0; }
                this.n += 1;
                [#{action: "hotcue", deck: 1, index: this.n - 1, kind: "press"},
                 #{action: "fader", deck: 0, kind: "abs", value: 7.0}]
            }"#;
        let mut s = Script::compile(src).unwrap();
        s.midi(M, false).unwrap();
        let (ev, handled) = s.midi(M, false).unwrap();
        assert!(handled);
        assert_eq!(ev[0], ActionEvent::press(Action::Hotcue { deck: 1, index: 1 }));
        assert_eq!(ev[1].value, Value::Abs(1.0));
        assert_eq!(s.midi(MidiMsg { d1: 6, ..M }, false).unwrap(), (vec![], false));
    }

    #[test]
    fn sandbox_stops_abuse() {
        let body = |b: &str| Script::compile(&format!("fn midi(a,b,c,d) {{ {b} }}"));
        for evil in ["loop { }", "let x = \"a\"; loop { x += x; }", "let v = []; loop { v.push(1); }", "midi(a,b,c,d)"]
        {
            assert!(body(evil).unwrap().midi(M, false).is_err(), "{evil}");
        }
        for evil in ["eval(\"1\")", "import \"fs\" as f;"] {
            assert!(body(evil).is_err(), "{evil}");
        }
        for unknown in ["open_file(\"/etc/passwd\")", "system(\"ls\")", "[#{action: \"formater\"}]"] {
            assert!(body(unknown).map(|mut s| s.midi(M, false)).is_ok_and(|r| r.is_err()), "{unknown}");
        }
        assert!(Script::compile("fn autre() {}").is_err());
    }
}
