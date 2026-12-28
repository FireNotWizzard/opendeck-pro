//! Barre de recherche : mots libres, `#étiquette` et filtres `champ:valeur`.
//!
//! `bpm:120-128 key:~8A genre:house année:>2015 -remix` : chaque filtre devient une règle typée, la
//! même que celles des crates intelligentes. Un filtre incomplet ou inconnu est simplement ignoré,
//! pour que la liste ne se vide pas pendant la frappe.

use opendeck_analyzer::Key;

use crate::smart::{Field, Join, Op, Operand, Rule};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    /// Requête FTS5 sûre, vide s'il n'y a aucun mot libre.
    pub fts: String,
    pub rules: Vec<Rule>,
}

const MAX_WORDS: usize = 24;

fn field(name: &str) -> Option<Field> {
    Some(match name {
        "titre" | "title" => Field::Title,
        "artiste" | "artist" => Field::Artist,
        "album" => Field::Album,
        "genre" => Field::Genre,
        "commentaire" | "comment" => Field::Comment,
        "label" => Field::Label,
        "remix" | "remixer" => Field::Remixer,
        "dossier" | "chemin" | "path" | "folder" => Field::Path,
        "format" | "codec" => Field::Codec,
        "tag" | "étiquette" | "etiquette" => Field::Tag,
        "key" | "clé" | "cle" | "tonalité" | "tonalite" => Field::Key,
        "bpm" | "tempo" => Field::Bpm,
        "énergie" | "energie" | "energy" => Field::Energy,
        "danse" | "dance" => Field::Danceability,
        "voix" | "vocal" => Field::Vocal,
        "année" | "annee" | "year" => Field::Year,
        "note" | "étoiles" | "etoiles" | "rating" | "stars" => Field::Rating,
        "lectures" | "plays" | "played" => Field::PlayCount,
        "durée" | "duree" | "duration" => Field::Duration,
        "débit" | "debit" | "bitrate" => Field::Bitrate,
        "ajouté" | "ajoute" | "added" => Field::AddedDays,
        _ => return None,
    })
}

fn cond(field: Field, op: Op, value: Operand, value2: Option<Operand>) -> Rule {
    Rule::Cond { field, op, value: Some(value), value2 }
}

/// `3:30` ou `210` : des secondes.
fn number(f: Field, s: &str) -> Option<f64> {
    if f == Field::Duration
        && let Some((m, s)) = s.split_once(':')
    {
        return Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().unwrap_or(0.0));
    }
    s.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite())
}

fn rule(f: Field, v: &str) -> Option<Rule> {
    let v = v.trim();
    if v.is_empty() {
        return None;
    }
    match f {
        Field::Key => {
            let near = v.starts_with('~') || v.ends_with('+');
            let v = v.trim_matches(['~', '+']);
            Key::parse(v)?;
            Some(cond(f, if near { Op::Compatible } else { Op::Is }, Operand::Text(v.into()), None))
        }
        Field::Bpm
        | Field::Energy
        | Field::Danceability
        | Field::Vocal
        | Field::Year
        | Field::Rating
        | Field::PlayCount
        | Field::Duration
        | Field::Bitrate
        | Field::AddedDays => {
            for (sign, op) in [(">=", Op::Gte), ("<=", Op::Lte), (">", Op::Gt), ("<", Op::Lt), ("=", Op::Is)] {
                if let Some(r) = v.strip_prefix(sign) {
                    return Some(cond(f, op, Operand::Num(number(f, r)?), None));
                }
            }
            if let Some((a, b)) = v.split_once('-').filter(|(a, b)| !a.is_empty() && !b.is_empty()) {
                return Some(cond(f, Op::Between, Operand::Num(number(f, a)?), Some(Operand::Num(number(f, b)?))));
            }
            let n = number(f, v)?;
            // « bpm:128 » trouve aussi 127,6 : c'est ce qui est affiché arrondi.
            if f == Field::Bpm && !v.contains(['.', ',']) {
                return Some(cond(f, Op::Between, Operand::Num(n - 0.5), Some(Operand::Num(n + 0.499))));
            }
            Some(cond(f, Op::Is, Operand::Num(n), None))
        }
        Field::Tag => Some(cond(f, Op::Is, Operand::Text(v.into()), None)),
        _ => match v.strip_prefix('=') {
            Some(r) => Some(cond(f, Op::Is, Operand::Text(r.into()), None)),
            None => Some(cond(f, Op::Contains, Operand::Text(v.into()), None)),
        },
    }
}

/// Découpe sur les espaces en respectant les guillemets : `artiste:"Daft Punk"` reste d'un bloc.
fn words(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (vec![], String::new(), false);
    for c in s.chars() {
        match c {
            '"' | '“' | '”' | '«' | '»' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.truncate(MAX_WORDS);
    out
}

pub fn parse(s: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut fts: Vec<String> = vec![];
    for w in words(s) {
        let (neg, body) = match w.strip_prefix('-').filter(|r| r.chars().next().is_some_and(char::is_alphanumeric)) {
            Some(r) => (true, r),
            None => (false, w.as_str()),
        };
        let push = |r: Rule, p: &mut Parsed| {
            p.rules.push(if neg { Rule::Group { join: Join::Not, rules: vec![r] } } else { r });
        };
        if let Some(t) = body.strip_prefix('#').map(str::trim).filter(|t| !t.is_empty()) {
            push(cond(Field::Tag, Op::Is, Operand::Text(t.into()), None), &mut p);
            continue;
        }
        if let Some((k, v)) = body.split_once(':')
            && let Some(f) = field(&k.to_lowercase())
        {
            if let Some(r) = rule(f, v) {
                push(r, &mut p);
            }
            continue;
        }
        if neg {
            let any = [Field::Title, Field::Artist, Field::Album, Field::Genre]
                .map(|f| cond(f, Op::Contains, Operand::Text(body.into()), None));
            push(Rule::Group { join: Join::Or, rules: any.into() }, &mut p);
            continue;
        }
        // Tout sauf lettres et chiffres devient séparateur : aucun opérateur FTS5 ne passe.
        for part in body.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()) {
            fts.push(format!("\"{part}\"*"));
        }
    }
    p.fts = fts.join(" ");
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_become_typed_rules() {
        let p = parse("daft bpm:120-128 key:~8A artiste:\"Daft Punk\" -remix #été durée:<4:30");
        assert_eq!(p.fts, "\"daft\"*");
        assert_eq!(p.rules.len(), 6);
        assert_eq!(p.rules[0], cond(Field::Bpm, Op::Between, Operand::Num(120.0), Some(Operand::Num(128.0))));
        assert_eq!(p.rules[1], cond(Field::Key, Op::Compatible, Operand::Text("8A".into()), None));
        assert_eq!(p.rules[2], cond(Field::Artist, Op::Contains, Operand::Text("Daft Punk".into()), None));
        assert!(matches!(&p.rules[3], Rule::Group { join: Join::Not, .. }));
        assert_eq!(p.rules[5], cond(Field::Duration, Op::Lt, Operand::Num(270.0), None));
        for r in &p.rules {
            assert!(crate::smart::compile(r).is_ok(), "{r:?}");
        }
    }

    #[test]
    fn unfinished_or_hostile_input_is_harmless() {
        for s in [
            "bpm:",
            "bpm:1x",
            "key:Z9",
            "key:",
            "annee:>",
            "artist:\"",
            "\"\"\"",
            "-",
            "--",
            "#",
            ":::",
            "a:b OR 1=1 --",
        ] {
            for r in parse(s).rules {
                assert!(crate::smart::compile(&r).is_ok(), "{s}");
            }
        }
        // Un champ inconnu reste une recherche de mots.
        assert_eq!(parse("AC:DC").fts, "\"AC\"* \"DC\"*");
        assert_eq!(parse("NEAR(a b)").fts, "\"NEAR\"* \"a\"* \"b\"*");
    }
}
