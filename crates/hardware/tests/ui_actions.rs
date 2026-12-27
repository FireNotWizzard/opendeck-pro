//! Chaque fonction proposée par l'écran MIDI Learn doit être comprise par le cœur, sans champ en trop ni manquant.
use opendeck_hardware::Action;

#[test]
fn every_action_offered_by_the_interface_is_known() {
    let all: Vec<serde_json::Value> = serde_json::from_str(include_str!("ui-actions.json")).unwrap();
    assert!(all.len() > 200, "{}", all.len());
    for v in all {
        let a: Action = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v} : {e}"));
        let back = serde_json::to_value(a).unwrap();
        for (k, x) in v.as_object().unwrap() {
            let same = match (x.as_f64(), back[k].as_f64()) {
                (Some(p), Some(q)) => (p - q).abs() < 1e-6,
                _ => *x == back[k],
            };
            assert!(same, "champ « {k} » ignoré : {v} relu {back}");
        }
    }
}
