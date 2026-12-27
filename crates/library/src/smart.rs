//! Crates intelligentes : arbre de règles compilé en SQL paramétré.
//!
//! Aucune valeur ni aucun nom de colonne venant de l'utilisateur n'est jamais inséré dans le SQL :
//! les colonnes sortent d'une liste fermée et les valeurs passent toutes par des paramètres.

use opendeck_analyzer::Key;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::error::{Result, reject};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Join {
    And,
    Or,
    /// Aucune des règles filles.
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Title,
    Artist,
    Album,
    Genre,
    Comment,
    Label,
    Remixer,
    Path,
    Source,
    Color,
    Codec,
    Tag,
    Key,
    Bpm,
    Energy,
    Danceability,
    Vocal,
    Mood,
    Year,
    Rating,
    PlayCount,
    Duration,
    Bitrate,
    /// Jours écoulés depuis l'ajout.
    AddedDays,
    /// Jours écoulés depuis la dernière lecture.
    PlayedDays,
    Analyzed,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Is,
    IsNot,
    Contains,
    NotContains,
    StartsWith,
    Gt,
    Gte,
    Lt,
    Lte,
    Between,
    IsEmpty,
    IsNotEmpty,
    /// Camelot : même tonalité, ±1, relative ; `value2 = "boost"` ajoute le +7.
    Compatible,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Operand {
    Bool(bool),
    Num(f64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Rule {
    Group {
        join: Join,
        rules: Vec<Rule>,
    },
    Cond {
        field: Field,
        op: Op,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<Operand>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value2: Option<Operand>,
    },
}

enum Kind {
    Text(&'static str),
    Num(&'static str),
    Flag(&'static str),
    Tag,
    Key,
}

const NOW: &str = "CAST(strftime('%s','now') AS INTEGER)";

fn kind(f: Field) -> Kind {
    use Field::*;
    match f {
        Title => Kind::Text("t.title"),
        Artist => Kind::Text("t.artist"),
        Album => Kind::Text("t.album"),
        Genre => Kind::Text("t.genre"),
        Comment => Kind::Text("t.comment"),
        Label => Kind::Text("t.label"),
        Remixer => Kind::Text("t.remixer"),
        Path => Kind::Text("t.path"),
        Source => Kind::Text("t.source"),
        Color => Kind::Text("t.color"),
        Codec => Kind::Text("t.codec"),
        Tag => Kind::Tag,
        Key => Kind::Key,
        Bpm => Kind::Num("t.bpm"),
        Energy => Kind::Num("t.energy"),
        Danceability => Kind::Num("t.danceability"),
        Vocal => Kind::Num("t.vocal"),
        Mood => Kind::Num("t.mood"),
        Year => Kind::Num("t.year"),
        Rating => Kind::Num("t.rating"),
        PlayCount => Kind::Num("t.play_count"),
        Duration => Kind::Num("t.duration"),
        Bitrate => Kind::Num("t.bitrate"),
        AddedDays => Kind::Num("((@now - t.added_at) / 86400.0)"),
        PlayedDays => Kind::Num("((@now - t.last_played) / 86400.0)"),
        Analyzed => Kind::Flag("t.analyzed"),
        Missing => Kind::Flag("t.missing"),
    }
}

const MAX_DEPTH: usize = 8;
const MAX_RULES: usize = 200;

struct Compiler {
    params: Vec<Value>,
    count: usize,
}

/// Échappe `%`, `_` et `\` pour un `LIKE … ESCAPE '\'`.
fn like(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn text(v: &Option<Operand>) -> Result<String> {
    match v {
        Some(Operand::Text(s)) if s.len() <= 1_000 => Ok(s.clone()),
        Some(Operand::Num(n)) => Ok(n.to_string()),
        _ => reject("règle : texte attendu"),
    }
}

fn num(v: &Option<Operand>) -> Result<f64> {
    match v {
        Some(Operand::Num(n)) if n.is_finite() => Ok(*n),
        Some(Operand::Text(s)) => match s.trim().replace(',', ".").parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(n),
            _ => reject("règle : nombre attendu"),
        },
        _ => reject("règle : nombre attendu"),
    }
}

impl Compiler {
    fn bind(&mut self, v: impl Into<Value>) -> &'static str {
        self.params.push(v.into());
        "?"
    }

    fn rule(&mut self, r: &Rule, depth: usize) -> Result<String> {
        self.count += 1;
        if depth > MAX_DEPTH || self.count > MAX_RULES {
            return reject("règles trop complexes");
        }
        match r {
            Rule::Group { join, rules } => {
                if rules.is_empty() {
                    return Ok("1".into());
                }
                let parts = rules.iter().map(|r| self.rule(r, depth + 1)).collect::<Result<Vec<_>>>()?;
                Ok(match join {
                    Join::And => format!("({})", parts.join(" AND ")),
                    Join::Or => format!("({})", parts.join(" OR ")),
                    Join::Not => format!("(NOT ({}))", parts.join(" OR ")),
                })
            }
            Rule::Cond { field, op, value, value2 } => self.cond(*field, *op, value, value2),
        }
    }

    fn cond(&mut self, f: Field, op: Op, v: &Option<Operand>, v2: &Option<Operand>) -> Result<String> {
        match kind(f) {
            Kind::Text(col) => self.text_cond(col, op, v),
            Kind::Num(expr) => {
                let expr = expr.replace("@now", NOW);
                let sym = match op {
                    Op::Is => "=",
                    Op::IsNot => "<>",
                    Op::Gt => ">",
                    Op::Gte => ">=",
                    Op::Lt => "<",
                    Op::Lte => "<=",
                    Op::Between => {
                        let (a, b) = (num(v)?, num(v2)?);
                        self.bind(a.min(b));
                        self.bind(a.max(b));
                        return Ok(format!("(COALESCE({expr} BETWEEN ? AND ?, 0))"));
                    }
                    Op::IsEmpty => return Ok(format!("({expr} IS NULL OR {expr} = 0)")),
                    Op::IsNotEmpty => return Ok(format!("({expr} IS NOT NULL AND {expr} <> 0)")),
                    _ => return reject("opérateur incompatible avec ce champ"),
                };
                let n = num(v)?;
                self.bind(n);
                // Un tempo affiché « 128 » doit correspondre à 127,99.
                if f == Field::Bpm && matches!(op, Op::Is | Op::IsNot) {
                    let neg = if op == Op::Is { "" } else { "NOT " };
                    return Ok(format!("({neg}COALESCE(ABS({expr} - ?) < 0.05, 0))"));
                }
                Ok(format!("(COALESCE({expr} {sym} ?, 0))"))
            }
            Kind::Flag(col) => {
                let on = matches!(v, Some(Operand::Bool(true)) | None);
                let on = if op == Op::IsNot { !on } else { on };
                Ok(format!("({col} = {})", i32::from(on)))
            }
            Kind::Tag => {
                let sub =
                    "EXISTS (SELECT 1 FROM track_tags tt JOIN tags g ON g.id = tt.tag_id WHERE tt.track_id = t.id";
                Ok(match op {
                    Op::IsEmpty => format!("(NOT {sub}))"),
                    Op::IsNotEmpty => format!("({sub}))"),
                    Op::Is | Op::IsNot | Op::Contains | Op::NotContains => {
                        let s = text(v)?;
                        let s = s.trim().trim_start_matches('#');
                        self.bind(if matches!(op, Op::Is | Op::IsNot) { like(s) } else { format!("%{}%", like(s)) });
                        let neg = if matches!(op, Op::IsNot | Op::NotContains) { "NOT " } else { "" };
                        format!("({neg}{sub} AND g.name LIKE ? ESCAPE '\\'))")
                    }
                    _ => return reject("opérateur incompatible avec les étiquettes"),
                })
            }
            Kind::Key => {
                match op {
                    Op::IsEmpty => return Ok("(t.key IS NULL)".into()),
                    Op::IsNotEmpty => return Ok("(t.key IS NOT NULL)".into()),
                    _ => {}
                }
                let s = text(v)?;
                let Some(k) = Key::parse(&s) else { return reject("tonalité inconnue") };
                let floor = if matches!(v2, Some(Operand::Text(b)) if b == "boost") { 0.62 } else { 0.85 };
                let keys: Vec<Key> = match op {
                    Op::Is | Op::IsNot => vec![k],
                    Op::Compatible => (0..24).map(Key).filter(|o| k.compatibility(*o) >= floor).collect(),
                    _ => return reject("opérateur incompatible avec la tonalité"),
                };
                let marks = keys.iter().map(|k| self.bind(k.0 as i64)).collect::<Vec<_>>().join(",");
                let neg = if op == Op::IsNot { "NOT " } else { "" };
                Ok(format!("(COALESCE(t.key {neg}IN ({marks}), 0))"))
            }
        }
    }

    fn text_cond(&mut self, col: &str, op: Op, v: &Option<Operand>) -> Result<String> {
        let (neg, pat) = match op {
            Op::IsEmpty => return Ok(format!("({col} = '')")),
            Op::IsNotEmpty => return Ok(format!("({col} <> '')")),
            Op::Is => ("", like(&text(v)?)),
            Op::IsNot => ("NOT ", like(&text(v)?)),
            Op::Contains => ("", format!("%{}%", like(&text(v)?))),
            Op::NotContains => ("NOT ", format!("%{}%", like(&text(v)?))),
            Op::StartsWith => ("", format!("{}%", like(&text(v)?))),
            _ => return reject("opérateur incompatible avec un texte"),
        };
        self.bind(pat);
        Ok(format!("({col} {neg}LIKE ? ESCAPE '\\')"))
    }
}

/// Compile une règle en condition SQL sur l'alias `t`, avec ses paramètres.
pub fn compile(r: &Rule) -> Result<(String, Vec<Value>)> {
    let mut c = Compiler { params: vec![], count: 0 };
    let sql = c.rule(r, 0)?;
    Ok((sql, c.params))
}
