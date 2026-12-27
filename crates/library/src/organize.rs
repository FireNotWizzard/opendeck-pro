//! Rangement physique `<Racine>/<Genre>/<Année>/<Artiste> - <Titre>.<ext>` avec aperçu et annulation.
//!
//! Chaque déplacement est inscrit au journal avant d'être fait : après une coupure de courant,
//! [`Library::recover_organize`] remet la base en accord avec le disque.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::{Library, now};
use crate::error::{LibError, Result, reject};
use crate::model::Track;
use crate::paths::{ensure_inside, sanitize_file_name, unique_path};
use crate::scan::hash_file;

pub const DEFAULT_TEMPLATE: &str = "{genre}/{annee}/{artiste} - {titre}";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Skip {
    AlreadyInPlace,
    FileMissing,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub track_id: i64,
    pub from: String,
    pub to: String,
    pub skip: Option<Skip>,
    /// Un autre fichier portait déjà ce nom, un suffixe a été ajouté.
    pub renamed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub id: i64,
    pub root: String,
    pub created_at: i64,
    pub state: String,
    pub moved: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeReport {
    pub batch: i64,
    pub done: usize,
    pub failed: Vec<(String, String)>,
}

fn field(t: &Track, name: &str) -> Option<String> {
    let or = |s: &str, d: &str| if s.trim().is_empty() { d.to_string() } else { s.to_string() };
    Some(match name {
        "genre" => or(&t.genre, "Sans genre"),
        "annee" | "year" => t.year.map_or_else(|| "Année inconnue".into(), |y| y.to_string()),
        "artiste" | "artist" => or(&t.artist, "Artiste inconnu"),
        "titre" | "title" => or(&t.title, "Sans titre"),
        "album" => or(&t.album, "Sans album"),
        "label" => or(&t.label, "Sans label"),
        "bpm" => t.bpm.map_or_else(|| "BPM inconnu".into(), |b| format!("{b:.0}")),
        "tonalite" | "key" => t.camelot.clone().unwrap_or_else(|| "Tonalité inconnue".into()),
        "energie" | "energy" => t.energy.map_or_else(|| "0".into(), |e| e.to_string()),
        _ => return None,
    })
}

/// Remplit le modèle. Seuls les `/` du modèle créent des dossiers : ceux des tags sont neutralisés.
pub fn render(template: &str, t: &Track) -> Result<PathBuf> {
    if template.trim().is_empty() || template.len() > 300 {
        return reject("modèle de rangement vide ou trop long");
    }
    let mut out = PathBuf::new();
    for part in template.split('/') {
        let mut s = String::new();
        let mut rest = part;
        while let Some(i) = rest.find('{') {
            s.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('}') else { return reject("modèle : accolade non fermée") };
            let name = &rest[i + 1..i + j];
            match field(t, name) {
                Some(v) => s.push_str(&v),
                None => return reject(format!("modèle : champ inconnu « {name} »")),
            }
            rest = &rest[i + j + 1..];
        }
        s.push_str(rest);
        out.push(sanitize_file_name(&s));
    }
    Ok(out)
}

impl Library {
    /// Calcule les déplacements sans rien toucher.
    pub fn organize_preview(&self, ids: &[i64], root: &Path, template: &str) -> Result<Vec<Move>> {
        let root = dunce::canonicalize(root)?;
        let mut planned: HashSet<PathBuf> = HashSet::new();
        let mut out = vec![];
        for t in self.tracks_by_ids(ids)? {
            let from = PathBuf::from(&t.path);
            let ext = from.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let mut rel = render(template, &t)?;
            let name = format!("{}.{ext}", rel.file_name().and_then(|n| n.to_str()).unwrap_or("Sans titre"));
            rel.set_file_name(name);
            let want = root.join(rel);
            ensure_inside(&root, &want)?;
            if !from.is_file() {
                out.push(Move {
                    track_id: t.id,
                    from: t.path,
                    to: String::new(),
                    skip: Some(Skip::FileMissing),
                    renamed: false,
                });
                continue;
            }
            let same = |a: &Path| a.canonicalize().ok() == from.canonicalize().ok();
            if want.exists() && same(&want) {
                planned.insert(want.clone());
                let to = want.to_string_lossy().into_owned();
                out.push(Move { track_id: t.id, from: t.path, to, skip: Some(Skip::AlreadyInPlace), renamed: false });
                continue;
            }
            // Comparaison en minuscules : macOS et Windows confondent `A.mp3` et `a.mp3`.
            let fold = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
            let to = unique_path(&want, |p| p.exists() || planned.contains(&fold(p)));
            planned.insert(fold(&to));
            out.push(Move {
                track_id: t.id,
                from: t.path,
                renamed: to != want,
                to: to.to_string_lossy().into_owned(),
                skip: None,
            });
        }
        Ok(out)
    }

    /// Exécute un aperçu. Un échec isolé n'interrompt pas le reste et ne perd aucun fichier.
    pub fn organize_apply(
        &self,
        moves: &[Move],
        root: &Path,
        progress: &dyn Fn(usize, usize),
    ) -> Result<OrganizeReport> {
        let root = dunce::canonicalize(root)?;
        let todo: Vec<&Move> = moves.iter().filter(|m| m.skip.is_none()).collect();
        for m in &todo {
            ensure_inside(&root, Path::new(&m.to))?;
            // L'aperçu fait un aller-retour par l'interface : la source doit toujours être celle de la base.
            if self.track(m.track_id)?.path != m.from {
                return reject("l'aperçu n'est plus à jour, relancez-le");
            }
        }
        let batch = {
            let mut c = self.db();
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO organize_batches(root,created_at,state) VALUES (?1,?2,'running')",
                params![root.to_string_lossy(), now()],
            )?;
            let id = tx.last_insert_rowid();
            for (i, m) in todo.iter().enumerate() {
                tx.execute(
                    "INSERT INTO organize_ops(batch_id,seq,track_id,src,dst,state) VALUES (?1,?2,?3,?4,?5,'pending')",
                    params![id, i as i64, m.track_id, m.from, m.to],
                )?;
            }
            tx.commit()?;
            id
        };
        let mut r = OrganizeReport { batch, ..Default::default() };
        for (i, m) in todo.iter().enumerate() {
            match move_file(Path::new(&m.from), Path::new(&m.to)) {
                Ok(()) => {
                    self.finish_op(batch, i as i64, m.track_id, &m.to, "done")?;
                    r.done += 1;
                }
                Err(e) => {
                    self.db().execute(
                        "UPDATE organize_ops SET state='failed' WHERE batch_id=?1 AND seq=?2",
                        params![batch, i as i64],
                    )?;
                    r.failed.push((m.from.clone(), e.to_string()));
                }
            }
            progress(i + 1, todo.len());
        }
        self.db().execute("UPDATE organize_batches SET state='done' WHERE id=?1", [batch])?;
        Ok(r)
    }

    fn finish_op(&self, batch: i64, seq: i64, track: i64, path: &str, state: &str) -> Result<()> {
        let mut c = self.db();
        let tx = c.transaction()?;
        tx.execute("UPDATE tracks SET path=?1, missing=0 WHERE id=?2", params![path, track])?;
        tx.execute("UPDATE organize_ops SET state=?1 WHERE batch_id=?2 AND seq=?3", params![state, batch, seq])?;
        tx.commit()?;
        Ok(())
    }

    pub fn organize_batches(&self) -> Result<Vec<Batch>> {
        Ok(self
            .db()
            .prepare(
                "SELECT b.id,b.root,b.created_at,b.state,(SELECT COUNT(*) FROM organize_ops o WHERE o.batch_id=b.id AND o.state='done')
                 FROM organize_batches b ORDER BY b.id DESC LIMIT 50",
            )?
            .query_map([], |r| {
                Ok(Batch { id: r.get(0)?, root: r.get(1)?, created_at: r.get(2)?, state: r.get(3)?, moved: r.get(4)? })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn ops(&self, batch: i64, state: &str) -> Result<Vec<(i64, i64, String, String)>> {
        Ok(self
            .db()
            .prepare("SELECT seq,track_id,src,dst FROM organize_ops WHERE batch_id=?1 AND state=?2 ORDER BY seq DESC")?
            .query_map(params![batch, state], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Remet chaque fichier à sa place d'origine.
    pub fn organize_undo(&self, batch: i64) -> Result<OrganizeReport> {
        let root: String =
            self.db().query_row("SELECT root FROM organize_batches WHERE id=?1", [batch], |r| r.get(0))?;
        let mut r = OrganizeReport { batch, ..Default::default() };
        for (seq, track, src, dst) in self.ops(batch, "done")? {
            match move_file(Path::new(&dst), Path::new(&src)) {
                Ok(()) => {
                    self.finish_op(batch, seq, track, &src, "undone")?;
                    remove_empty_dirs(Path::new(&dst), Path::new(&root));
                    r.done += 1;
                }
                Err(e) => r.failed.push((dst, e.to_string())),
            }
        }
        let state = if r.failed.is_empty() { "undone" } else { "partial" };
        self.db().execute("UPDATE organize_batches SET state=?1 WHERE id=?2", params![state, batch])?;
        Ok(r)
    }

    /// Après un arrêt brutal : un déplacement « en cours » est soit fait, soit pas commencé.
    pub fn recover_organize(&self) -> Result<usize> {
        let open: Vec<i64> = self.ids("SELECT id FROM organize_batches WHERE state='running'", [])?;
        let mut n = 0;
        for b in open {
            for (seq, track, src, dst) in self.ops(b, "pending")? {
                let (s, d) = (Path::new(&src).is_file(), Path::new(&dst).is_file());
                if d && !s {
                    self.finish_op(b, seq, track, &dst, "done")?;
                    n += 1;
                } else {
                    self.db().execute(
                        "UPDATE organize_ops SET state='failed' WHERE batch_id=?1 AND seq=?2",
                        params![b, seq],
                    )?;
                }
            }
            self.db().execute("UPDATE organize_batches SET state='done' WHERE id=?1", [b])?;
        }
        Ok(n)
    }
}

/// Supprime les dossiers devenus vides, de proche en proche, sans jamais toucher à `root`.
fn remove_empty_dirs(file: &Path, root: &Path) {
    let mut d = file.parent();
    while let Some(p) = d.filter(|p| *p != root && p.starts_with(root)) {
        // `remove_dir` échoue si le dossier contient quoi que ce soit : c'est voulu.
        if std::fs::remove_dir(p).is_err() {
            break;
        }
        d = p.parent();
    }
}

/// Déplace sans jamais écraser. Entre deux disques : copie, vérification SHA-256, puis suppression.
pub fn move_file(from: &Path, to: &Path) -> Result<()> {
    if !from.is_file() {
        return Err(LibError::NotFound(from.display().to_string()));
    }
    if to.exists() {
        return reject("un fichier existe déjà à cet emplacement");
    }
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d)?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_verified(from, to)?;
    std::fs::remove_file(from)?;
    Ok(())
}

/// Copie par fichier temporaire, synchronisée sur le disque et comparée à l'original.
pub fn copy_verified(from: &Path, to: &Path) -> Result<[u8; 32]> {
    let never = AtomicBool::new(false);
    let tmp = to.with_extension("opendeck-partiel");
    let run = || -> Result<[u8; 32]> {
        std::fs::copy(from, &tmp)?;
        std::fs::File::options().write(true).open(&tmp)?.sync_all()?;
        let (a, b) = (hash_file(from, &never)?, hash_file(&tmp, &never)?);
        if a != b {
            return reject("la copie diffère de l'original");
        }
        if to.exists() {
            return reject("un fichier existe déjà à cet emplacement");
        }
        std::fs::rename(&tmp, to)?;
        Ok(a)
    };
    run().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
