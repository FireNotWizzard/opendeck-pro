//! `opendeck-cli` : tout ce qui se fait sans fenêtre, utilisable depuis cron ou systemd.

mod controller;
mod serve;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use opendeck_core::api::{ListFormat, Request};
use opendeck_core::{App, Options, Paths, logs};
use opendeck_engine::encode::AudioFormat;
use opendeck_library::Library;
use opendeck_library::organize::DEFAULT_TEMPLATE;
use serde_json::{Value, json};

type Res<T = ()> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Parser)]
#[command(name = "opendeck-cli", version, about = "OpenDeck Pro en ligne de commande")]
struct Cli {
    /// Dossier de données (par défaut, celui de l'application).
    #[arg(long, global = true, env = "OPENDECK_DATA")]
    data_dir: Option<PathBuf>,
    /// Résultat en JSON sur la sortie standard.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum Playlist {
    M3u8,
    Rekordbox,
    Txt,
    Markdown,
    Csv,
    Json,
}

#[derive(Clone, Copy, ValueEnum)]
enum Audio {
    Wav,
    Flac,
    Ogg,
    Mp3,
}

#[derive(Subcommand)]
enum Cmd {
    /// Ajoute des fichiers ou des dossiers à la bibliothèque.
    Import {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Analyse tout ce qui ne l'est pas encore (tempo, tonalité, phrases, niveau).
    Analyze {
        /// Importe d'abord ces dossiers.
        paths: Vec<PathBuf>,
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Cherche les morceaux en double.
    Duplicates,
    /// Range les fichiers selon un modèle. Sans `--apply`, montre seulement ce qui serait fait.
    Organize {
        root: PathBuf,
        #[arg(long, default_value = DEFAULT_TEMPLATE)]
        template: String,
        #[arg(long)]
        apply: bool,
    },
    /// Annule un rangement.
    OrganizeUndo { batch: i64 },
    /// Liste les crates et leurs identifiants.
    Crates,
    /// Exporte une crate, ou toute la bibliothèque.
    ExportPlaylist {
        file: PathBuf,
        /// Nom ou identifiant de la crate.
        #[arg(long)]
        crate_name: Option<String>,
        #[arg(long, value_enum, default_value = "m3u8")]
        format: Playlist,
    },
    /// Copie des crates sur une clé USB, avec playlists et export rekordbox.
    ExportUsb {
        dir: PathBuf,
        /// Noms ou identifiants des crates.
        #[arg(required = true)]
        crates: Vec<String>,
    },
    /// Importe une collection rekordbox, Traktor, Serato ou M3U.
    ImportCollection { path: PathBuf },
    /// Sauvegarde la bibliothèque et vérifie son intégrité.
    Backup,
    /// Calcule les stems à l'avance (toute la bibliothèque, ou une crate).
    Stems {
        #[arg(long)]
        crate_name: Option<String>,
        /// Télécharge d'abord ce modèle, le vérifie et l'essaie : scnet-large, scnet, mel-roformer, mdx-vocals, mdx-4.
        #[arg(long)]
        install: Option<String>,
    },
    /// Rend un projet de la timeline exporté en JSON.
    Render {
        project: PathBuf,
        #[arg(long, default_value = ".")]
        out: PathBuf,
        #[arg(long, value_enum, default_value = "wav")]
        format: Audio,
    },
    /// Rapport de diagnostic anonymisé, avec autotest du moteur.
    Diag,
    /// Contrôleurs : ce qu'ils envoient, modèles reconnus, contrôleur virtuel.
    Controller {
        #[command(subcommand)]
        cmd: controller::Cmd,
    },
    /// Sert l'application à un navigateur de cet ordinateur.
    Serve {
        #[arg(long, default_value_t = 1421)]
        port: u16,
        /// Interface compilée (`apps/desktop/dist`).
        #[arg(long)]
        web: Option<PathBuf>,
        /// Sortie audio virtuelle et secrets en mémoire seulement.
        #[arg(long)]
        r#virtual: bool,
        /// Essais : la carte son virtuelle ne répond qu'après ce délai, en secondes.
        #[arg(long, default_value_t = 0, hide = true)]
        stalled_audio: u8,
    },
}

static STOP: AtomicBool = AtomicBool::new(false);

struct Out {
    json: bool,
}

impl Out {
    fn show(&self, v: &Value, human: impl FnOnce() -> String) {
        if self.json {
            println!("{v:#}");
        } else {
            println!("{}", human());
        }
    }
}

fn paths(dir: Option<&Path>) -> Res<Paths> {
    match dir {
        Some(d) => Ok(Paths::within(&std::path::absolute(d).map_err(text)?)),
        None => Paths::discover().ok_or_else(|| "dossier personnel introuvable : utilisez --data-dir".into()),
    }
}

/// Suit un travail de fond et affiche sa progression sur la sortie d'erreur.
fn follow(app: &Arc<App>, id: &Value) -> Res<Value> {
    let id = id.as_u64().ok_or("travail inconnu")?;
    let mut shown = -1;
    loop {
        let Some(j) = app.jobs.get(id) else { return Err("travail inconnu".into()) };
        let p = (j.progress * 100.0) as i32;
        if p / 10 != shown / 10 {
            shown = p;
            eprintln!("{} : {p} %", j.label);
        }
        match j.state {
            "running" => {}
            "done" => return Ok(j.result.unwrap_or(Value::Null)),
            _ => return Err(j.message.unwrap_or_else(|| "interrompu".into())),
        }
        if STOP.load(Ordering::Relaxed) {
            app.jobs.cancel(id);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn job(app: &Arc<App>, r: Request) -> Res<Value> {
    follow(app, &app.call(r)?)
}

fn wait_analysis(app: &Arc<App>) {
    let mut last = usize::MAX;
    loop {
        let v = app.app_state();
        let left = ["pending", "running"].iter().filter_map(|k| v["analysis"][k].as_u64()).sum::<u64>() as usize;
        if left == 0 {
            return;
        }
        if left != last {
            last = left;
            eprintln!("analyse : {left} restant(s)");
        }
        if STOP.load(Ordering::Relaxed) {
            app.cancel_analysis();
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn crate_id(l: &Library, name: &str) -> Res<i64> {
    let all = l.crates().map_err(text)?;
    let by_id = name.parse::<i64>().ok().filter(|i| all.iter().any(|c| c.id == *i));
    by_id
        .or_else(|| all.iter().find(|c| c.name.eq_ignore_ascii_case(name)).map(|c| c.id))
        .ok_or_else(|| format!("crate « {name} » introuvable"))
}

fn run(c: Cli) -> Res {
    let p = paths(c.data_dir.as_deref())?;
    p.create().map_err(text)?;
    let out = Out { json: c.json };
    let server = matches!(c.cmd, Cmd::Serve { .. });
    let _logs = logs::init(&p.logs, !server);
    let opts = |virtual_audio, batch| Options { virtual_audio, volatile_secrets: false, batch, ..Default::default() };
    let batch = || App::start(p.clone(), opts(true, true));
    if !server {
        ctrlc::set_handler(|| {
            if STOP.swap(true, Ordering::Relaxed) {
                std::process::exit(130);
            }
            eprintln!("arrêt demandé, fin de l'opération en cours…");
        })
        .map_err(text)?;
    }
    let lib = || Library::open(&p.database()).map_err(text);
    match c.cmd {
        Cmd::Import { paths } => {
            let abs: Vec<PathBuf> = paths.iter().map(|p| std::path::absolute(p).map_err(text)).collect::<Res<_>>()?;
            let r = lib()?.import(&abs, "cli", &STOP, &|n, t| {
                if n % 100 == 0 {
                    eprintln!("{n}/{t}");
                }
            });
            let r = r.map_err(text)?;
            let v = json!({ "added": r.added.len(), "updated": r.updated.len(), "unchanged": r.unchanged, "rejected": r.rejected });
            out.show(&v, || {
                let mut s = format!(
                    "{} ajouté(s), {} mis à jour, {} inchangé(s), {} refusé(s)",
                    r.added.len(),
                    r.updated.len(),
                    r.unchanged,
                    r.rejected_count
                );
                r.rejected.iter().for_each(|(p, m)| s += &format!("\n  {p} : {m}"));
                s
            });
        }
        Cmd::Analyze { paths, workers } => {
            let app = batch()?;
            if let Some(w) = workers {
                app.set_workers(w);
            }
            if !paths.is_empty() {
                let paths = paths.iter().map(|p| std::path::absolute(p).map_err(text)).collect::<Res<_>>()?;
                job(&app, Request::Import { paths })?;
            }
            let n = app.call(Request::AnalyzeAll)?;
            wait_analysis(&app);
            let s = app.lib.stats().map_err(text)?;
            app.shutdown();
            out.show(&json!({ "queued": n, "analyzed": s.analyzed, "tracks": s.tracks }), || {
                format!("{} morceau(x) analysé(s) sur {}", s.analyzed, s.tracks)
            });
        }
        Cmd::Duplicates => {
            let g = lib()?.duplicates(&STOP, &|_| {}).map_err(text)?;
            out.show(&serde_json::to_value(&g).map_err(text)?, || {
                if g.is_empty() {
                    return "aucun doublon".into();
                }
                g.iter()
                    .map(|g| {
                        let l: Vec<String> = g
                            .tracks
                            .iter()
                            .map(|t| format!("  {} {}", if t.id == g.keep { "garder " } else { "doublon" }, t.path))
                            .collect();
                        format!("{} ({:.0} %)\n{}", g.tracks[0].display(), g.similarity * 100.0, l.join("\n"))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Cmd::Organize { root, template, apply } => {
            let l = lib()?;
            l.recover_organize().map_err(text)?;
            let root = std::path::absolute(root).map_err(text)?;
            let m = l.organize_preview(&l.all_ids().map_err(text)?, &root, &template).map_err(text)?;
            if apply {
                let r = l.organize_apply(&m, &root, &|_, _| {}).map_err(text)?;
                out.show(&serde_json::to_value(&r).map_err(text)?, || {
                    format!(
                        "{} fichier(s) rangé(s), {} échec(s). Annuler : opendeck-cli organize-undo {}",
                        r.done,
                        r.failed.len(),
                        r.batch
                    )
                });
            } else {
                out.show(&serde_json::to_value(&m).map_err(text)?, || {
                    let todo: Vec<String> =
                        m.iter().filter(|m| m.skip.is_none()).map(|m| format!("{}\n  → {}", m.from, m.to)).collect();
                    format!(
                        "{}\n{} déplacement(s) prévu(s). Relancez avec --apply pour les effectuer.",
                        todo.join("\n"),
                        todo.len()
                    )
                });
            }
        }
        Cmd::OrganizeUndo { batch } => {
            let r = lib()?.organize_undo(batch).map_err(text)?;
            out.show(&serde_json::to_value(&r).map_err(text)?, || format!("{} fichier(s) remis en place", r.done));
        }
        Cmd::Crates => {
            let c = lib()?.crates().map_err(text)?;
            out.show(&serde_json::to_value(&c).map_err(text)?, || {
                c.iter().map(|c| format!("{:>5}  {} ({})", c.id, c.name, c.count)).collect::<Vec<_>>().join("\n")
            });
        }
        Cmd::ExportPlaylist { file, crate_name, format } => {
            let app = batch()?;
            let id = crate_name.map(|n| crate_id(&app.lib, &n)).transpose()?;
            let f = match format {
                Playlist::M3u8 => ListFormat::M3u8,
                Playlist::Rekordbox => ListFormat::Rekordbox,
                Playlist::Txt => ListFormat::Txt,
                Playlist::Markdown => ListFormat::Markdown,
                Playlist::Csv => ListFormat::Csv,
                Playlist::Json => ListFormat::Json,
            };
            let v = app.export_crate(id, &std::path::absolute(file).map_err(text)?, f);
            app.shutdown();
            let v = v?;
            out.show(&v, || format!("{} morceau(x) exporté(s) dans {}", v["tracks"], v["path"].as_str().unwrap_or("")));
        }
        Cmd::ExportUsb { dir, crates } => {
            let l = lib()?;
            let ids: Vec<i64> = crates.iter().map(|c| crate_id(&l, c)).collect::<Res<_>>()?;
            let r = l.export_usb(&dir, &ids, &STOP, &|n, t| eprintln!("copie {n}/{t}")).map_err(text)?;
            out.show(&serde_json::to_value(&r).map_err(text)?, || {
                format!("{} copié(s), {} déjà présent(s), {} échec(s)", r.copied, r.reused, r.failed.len())
            });
        }
        Cmd::ImportCollection { path } => {
            let app = batch()?;
            let r = follow(&app, &json!(app.import_collection(std::path::absolute(path).map_err(text)?)?));
            app.cancel_analysis();
            app.shutdown();
            let r = r?;
            out.show(&r, || {
                format!(
                    "{} morceau(x), {} crate(s), {} repère(s), {} introuvable(s)",
                    r["tracks"], r["crates"], r["cues"], r["missing"]
                )
            });
        }
        Cmd::Backup => {
            let l = lib()?;
            let bad = l.check_integrity().map_err(text)?;
            let f = l.backup(&p.backups(), 30).map_err(text)?;
            out.show(&json!({ "file": f, "problems": bad }), || {
                format!(
                    "sauvegarde vérifiée : {}{}",
                    f.display(),
                    if bad.is_empty() { "" } else { "\nATTENTION : la base présente des anomalies" }
                )
            });
            if !bad.is_empty() {
                return Err(bad.join("\n"));
            }
        }
        Cmd::Stems { crate_name, install } => {
            let app = batch()?;
            if let Some(model) = install {
                match job(&app, Request::StemsInstall { model }) {
                    Ok(v) => eprintln!(
                        "{} prêt sur {}, {:.1} fois la vitesse de lecture",
                        v["model"].as_str().unwrap_or(""),
                        v["backend"].as_str().unwrap_or("CPU"),
                        v["speed"].as_f64().unwrap_or(0.0)
                    ),
                    Err(e) => {
                        app.shutdown();
                        return Err(e);
                    }
                }
            }
            let ids = match crate_name {
                Some(n) => {
                    let id = crate_id(&app.lib, &n)?;
                    let q = opendeck_library::Query {
                        crate_id: Some(id),
                        recursive: true,
                        limit: 1_000,
                        ..Default::default()
                    };
                    app.lib.search(&q).map_err(text)?.tracks.iter().map(|t| t.id).collect()
                }
                None => app.lib.all_ids().map_err(text)?,
            };
            let r = job(&app, Request::StemsPrepare { ids });
            app.shutdown();
            let r = r?;
            out.show(&r, || {
                let why = r["why"].as_str().map_or(String::new(), |w| format!(" : {w}"));
                format!("{} morceau(x) prêts, {} échec(s){why}", r["done"], r["failed"])
            });
        }
        Cmd::Render { project, out: dir, format } => {
            let j = std::fs::read_to_string(project).map_err(text)?;
            let project = serde_json::from_str(&j).map_err(|e| format!("projet illisible : {e}"))?;
            let format = match format {
                Audio::Wav => AudioFormat::Wav,
                Audio::Flac => AudioFormat::Flac,
                Audio::Ogg => AudioFormat::Ogg,
                Audio::Mp3 => AudioFormat::Mp3,
            };
            let app = batch()?;
            let dir = Some(std::path::absolute(dir).map_err(text)?);
            let r = job(&app, Request::TimelineExport { project, format, dir });
            app.shutdown();
            let r = r?;
            out.show(&r, || format!("mix rendu : {}", r["file"].as_str().unwrap_or("")));
        }
        Cmd::Diag => {
            let app = batch()?;
            let d = app.diagnostic();
            app.shutdown();
            println!("{:#}", d?);
        }
        Cmd::Controller { cmd } => controller::run(cmd, &p, &out)?,
        Cmd::Serve { port, web, r#virtual: v, stalled_audio } => {
            serve::run(p, Options { virtual_audio: v, volatile_secrets: v, batch: false, stalled_audio }, port, web)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erreur : {e}");
            ExitCode::FAILURE
        }
    }
}
