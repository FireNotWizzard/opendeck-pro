//! Contrat entre l'interface et le cœur : requêtes typées, réponses JSON, gros contenus en binaire.
//!
//! La fenêtre n'a accès à rien d'autre. Les champs inconnus sont refusés, les valeurs sont bornées
//! par les modules qui les reçoivent, et aucun secret n'est jamais renvoyé.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use opendeck_analyzer::queue::Priority;
use opendeck_engine::commands::EngineCmd;
use opendeck_engine::encode::AudioFormat;
use opendeck_engine::fx::{PRESETS, param_names};
use opendeck_engine::jam::PATCHES;
use opendeck_engine::pattern::{PATTERNS, STEPS, TRACKS};
use opendeck_engine::synth::DRUM_NAMES;
use opendeck_engine::timeline::{Project, TransitionStyle};
use opendeck_hardware::hub::{HubCmd, SimTransport};
use opendeck_hardware::mapping::Source;
use opendeck_hardware::mk2::{SimInput, layout};
use opendeck_hardware::{Need, builtin, mixxx as mixxx_map};
use opendeck_library::health::FixField;
use opendeck_library::interop::detect::{Places, detect};
use opendeck_library::interop::{
    TracklistFormat, TracklistRow, cue, engine_dj, m3u, mixxx, rekordbox, serato, tracklist, traktor, virtualdj,
};
use opendeck_library::model::{Query, SortKey, Track};
use opendeck_library::tags::{TagEdit, cover, write as write_tags};
use opendeck_library::validate::image_mime;
use opendeck_library::{CueKind, Rule, TrackPatch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::decks::{GridEdit, check_deck};
use crate::sources::{Browse, SourceId, Wanted};
use crate::{App, Event, Result, text};

/// Documents que l'interface peut créer ; les états internes ne lui sont pas accessibles.
const DOC_KINDS: [&str; 4] = ["fxPreset", "fxChain", "timeline", "smartRule"];
const MAX_DOC: usize = 8 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListFormat {
    M3u8,
    Rekordbox,
    Txt,
    Markdown,
    Csv,
    Json,
    /// Collection Traktor (NML).
    Traktor,
    /// Dossier `_Serato_` : `path` est le disque ou le dossier qui le contient.
    Serato,
    Cue,
}

impl ListFormat {
    fn tracklist(self) -> Option<TracklistFormat> {
        Some(match self {
            Self::Txt => TracklistFormat::Txt,
            Self::Markdown => TracklistFormat::Markdown,
            Self::Csv => TracklistFormat::Csv,
            Self::Json => TracklistFormat::Json,
            _ => return None,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    // Moteur et decks
    State,
    Catalog,
    Engine {
        cmds: Vec<EngineCmd>,
    },
    Load {
        deck: u8,
        id: i64,
        #[serde(default)]
        play: bool,
    },
    Eject {
        deck: u8,
    },
    Grid {
        deck: u8,
        edit: GridEdit,
    },
    CueEdit {
        deck: u8,
        kind: CueKind,
        index: u8,
        name: Option<String>,
        color: Option<String>,
    },
    LoopSave {
        deck: u8,
        index: u8,
    },
    LoopRecall {
        deck: u8,
        index: u8,
    },
    LoopDelete {
        deck: u8,
        index: u8,
    },
    FlipSave {
        deck: u8,
        name: String,
    },
    FlipLoad {
        deck: u8,
        id: i64,
    },
    FlipDelete {
        deck: u8,
        id: i64,
    },

    // Bibliothèque
    Search {
        query: Query,
    },
    /// Morceaux dans l'ordre demandé, sans ceux qui n'existent plus.
    Tracks {
        ids: Vec<i64>,
    },
    /// Paroles d'un morceau ; `online` autorise la recherche sur internet pour cette demande.
    Lyrics {
        id: i64,
        #[serde(default)]
        online: bool,
    },
    /// Relit les dossiers surveillés et repère les fichiers disparus.
    Refresh,
    /// Dossiers et fichiers audio d'un emplacement ; sans chemin, les points de départ utiles.
    Browse {
        path: Option<PathBuf>,
    },
    /// Emplacement, doublons et stems déjà prêts : ce que la fiche montre en plus des informations.
    TrackFile {
        id: i64,
    },
    Track {
        id: i64,
    },
    TrackDetails {
        id: i64,
    },
    TrackUpdate {
        id: i64,
        patch: TrackPatch,
        #[serde(default)]
        write_file: bool,
    },
    TracksRemove {
        ids: Vec<i64>,
    },
    Crates,
    CrateCreate {
        name: String,
        parent: Option<i64>,
        rules: Option<Rule>,
    },
    CrateUpdate {
        id: i64,
        name: Option<String>,
        rules: Option<Rule>,
        color: Option<String>,
    },
    CrateMove {
        id: i64,
        parent: Option<i64>,
        position: i64,
    },
    CrateDelete {
        id: i64,
    },
    CrateAdd {
        id: i64,
        tracks: Vec<i64>,
    },
    CrateRemove {
        id: i64,
        tracks: Vec<i64>,
    },
    CrateReorder {
        id: i64,
        tracks: Vec<i64>,
    },
    RuleCount {
        rule: Rule,
    },
    Facets,
    Import {
        paths: Vec<PathBuf>,
    },
    Analyze {
        ids: Vec<i64>,
        #[serde(default)]
        unlock: bool,
    },
    AnalyzeAll,
    AnalysisCancel,
    Duplicates,
    DuplicatesMerge {
        keep: i64,
        others: Vec<i64>,
    },
    OrganizePreview {
        ids: Vec<i64>,
        root: PathBuf,
        template: String,
    },
    OrganizeApply {
        ids: Vec<i64>,
        root: PathBuf,
        template: String,
    },
    OrganizeBatches,
    OrganizeUndo {
        batch: i64,
    },
    Relocate {
        roots: Vec<PathBuf>,
    },
    RelocateApply {
        moves: Vec<(i64, PathBuf)>,
    },
    ImportCollection {
        path: PathBuf,
    },
    /// Bibliothèques d'autres logiciels présentes sur l'ordinateur.
    DetectLibraries,
    Health,
    TagFixes,
    TagFixesApply {
        items: Vec<(i64, FixField)>,
    },
    TagBatches,
    TagUndo {
        batch: i64,
    },
    Albums,
    ExportCrate {
        id: Option<i64>,
        path: PathBuf,
        format: ListFormat,
    },
    ExportUsb {
        dir: PathBuf,
        crates: Vec<i64>,
    },
    Sessions,
    SessionPlays {
        id: i64,
    },
    SessionExport {
        id: i64,
        path: PathBuf,
        format: ListFormat,
    },
    Backup,

    // Documents de l'utilisateur
    DocList {
        kind: String,
    },
    DocGet {
        kind: String,
        name: String,
    },
    DocSave {
        kind: String,
        name: String,
        data: Value,
    },
    DocDelete {
        kind: String,
        name: String,
    },

    // Stems et sampler
    StemsStart {
        deck: u8,
    },
    StemsInfo,
    StemsMeasure,
    StemsInstall {
        model: String,
    },
    StemsRemove {
        model: String,
    },
    StemsPrepare {
        ids: Vec<i64>,
    },
    StemsPurge,
    SamplerLoad {
        bank: u8,
        slot: u8,
        path: Option<PathBuf>,
        track: Option<i64>,
    },
    SamplerCapture {
        deck: u8,
        bank: u8,
        slot: u8,
    },
    SamplerClear {
        bank: u8,
        slot: u8,
    },
    SamplerEdit {
        bank: u8,
        slot: u8,
        name: Option<String>,
        color: Option<String>,
    },

    // Assistant
    Suggest {
        id: i64,
        #[serde(default = "twenty")]
        limit: usize,
        crate_id: Option<i64>,
    },
    Compare {
        a: i64,
        b: i64,
    },
    AutomixAdd {
        ids: Vec<i64>,
        at: Option<usize>,
    },
    AutomixRemove {
        uid: u64,
    },
    AutomixMove {
        uid: u64,
        to: usize,
    },
    AutomixClear,
    AutomixSet {
        on: bool,
    },
    /// Lance la transition maintenant.
    AutomixSkip,
    /// Écarte le titre prévu ensuite.
    AutomixNext,
    AutomixSort {
        by: crate::automix::Order,
    },

    // Enregistrement, diffusion, timeline
    RecordStart {
        format: Option<AudioFormat>,
        split: Option<bool>,
    },
    RecordStop,
    BroadcastStart,
    BroadcastStop,
    TimelineBuild {
        name: String,
        ids: Vec<i64>,
        beats: f64,
        style: TransitionStyle,
    },
    TimelineTransition {
        project: Project,
        from: usize,
        to: usize,
        beats: f64,
        style: TransitionStyle,
    },
    TimelinePlay {
        project: Project,
        #[serde(default)]
        from: f64,
    },
    TimelineStop,
    TimelineExport {
        project: Project,
        format: AudioFormat,
        dir: Option<PathBuf>,
    },
    PreviewTrack {
        id: i64,
        #[serde(default)]
        from: f64,
    },
    PreviewStop,

    // Réglages, synchronisation, portail
    Settings {
        patch: Value,
    },
    SecretSet {
        name: String,
        value: String,
    },
    Secrets,
    CloudPush,
    CloudList,
    CloudRestore {
        name: String,
    },
    CloudPushFiles {
        crates: Vec<i64>,
    },
    CloudPullFiles,
    PortalOpen {
        #[serde(default)]
        remote: bool,
    },
    PortalClose,

    // Sources musicales : serveurs personnels et services
    Sources,
    /// Sans liste ni texte : l'accueil de la source. `cursor` : la suite d'une réponse précédente.
    SourceBrowse {
        source: SourceId,
        list: Option<String>,
        #[serde(default)]
        text: String,
        cursor: Option<String>,
    },
    /// Fichiers locaux de titres déjà affichés, sans rien redemander au service.
    SourceMatch {
        source: SourceId,
        tracks: Vec<Wanted>,
    },
    SourceConnect {
        source: SourceId,
    },
    SourceDisconnect {
        source: SourceId,
    },
    SourceLoad {
        source: SourceId,
        track: Wanted,
        deck: u8,
        #[serde(default)]
        play: bool,
    },
    /// Range des morceaux de serveur dans la bibliothèque sans les copier.
    SourceAdd {
        source: SourceId,
        tracks: Vec<Wanted>,
        crate_id: Option<i64>,
    },
    /// Copie définitive sur l'ordinateur.
    SourceFetch {
        source: SourceId,
        tracks: Vec<Wanted>,
    },
    SourceClip {
        source: SourceId,
        id: String,
    },
    SourceSync {
        source: SourceId,
        list: String,
        name: String,
    },
    Wanted,
    WantedAdd {
        source: Option<SourceId>,
        tracks: Vec<Wanted>,
    },
    WantedRemove {
        ids: Vec<i64>,
    },
    WantedExport {
        path: PathBuf,
    },
    /// Liste de titres : CSV, JSON, M3U8 ou texte.
    ListImport {
        path: PathBuf,
    },
    OpenLink {
        url: String,
    },

    // Matériel et diagnostic
    AudioDevices,
    /// Ouvre la fenêtre de réglages du pilote d'une carte ASIO.
    AudioPanel {
        id: String,
    },
    /// Écrit le timecode libre OpenDeck dans un fichier WAV, à graver ou à lire sur une platine numérique.
    DvsTimecode {
        path: PathBuf,
        minutes: u32,
    },
    HwLearn {
        on: bool,
        /// Nature de commande attendue par la fonction choisie.
        #[serde(default)]
        need: Need,
    },
    /// Appareils USB sans MIDI, listés seulement à la demande.
    HwUsb,
    /// Profil appliqué à un contrôleur : celui de l'utilisateur, sinon celui fourni avec l'application.
    HwProfile {
        name: String,
    },
    HwMonitor {
        on: bool,
        /// Pendant l'assistant de calibration : les gestes n'agissent pas sur les decks.
        #[serde(default)]
        quiet: bool,
    },
    HwSimulator {
        transport: Option<SimTransport>,
    },
    /// Dernier état connu du Mk2 virtuel : positions et voyants.
    HwSimState,
    HwSim {
        input: SimInput,
    },
    /// Allume un voyant du contrôleur nommé ; sans `source`, rend la main à l'application.
    HwLamp {
        device: String,
        source: Option<Source>,
        #[serde(default)]
        value: u8,
    },
    /// Branche un contrôleur MIDI simulé de ce nom, ou le débranche : essais sans matériel.
    HwPlug {
        name: Option<String>,
    },
    /// Messages envoyés par le contrôleur simulé ; rend ceux que l'application lui a renvoyés.
    HwMidi {
        bytes: Vec<[u8; 3]>,
    },
    HwRescan,
    /// Lit un profil OpenDeck ou un fichier de contrôleur Mixxx, sans l'enregistrer.
    ProfileRead {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        path: Option<PathBuf>,
    },
    Diagnostic,
    DiagnosticSave {
        path: PathBuf,
    },
    SelfTest,
    JobCancel {
        id: u64,
    },
}

fn twenty() -> usize {
    20
}

/// Contenus volumineux, demandés à part pour ne pas transiter en JSON.
#[derive(Debug, Deserialize)]
#[serde(tag = "blob", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum BlobRequest {
    Waveform {
        id: i64,
        #[serde(default)]
        overview: bool,
    },
    Cover {
        id: i64,
    },
    Video {
        deck: u8,
    },
    Cdg {
        deck: u8,
    },
    /// Pochette d'un service ou d'un serveur, relayée : la fenêtre n'a pas accès à Internet.
    SourceCover {
        source: SourceId,
        reference: String,
    },
}

pub struct Blob {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

fn ok<T: Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(text)
}

/// L'extension choisie dans la boîte de dialogue doit correspondre au format : on n'écrase jamais
/// un fichier d'un autre type.
fn read_profile(given: Option<String>, path: Option<PathBuf>) -> Result<mixxx_map::Imported> {
    let content = match (given, path) {
        (Some(t), _) => t,
        (None, Some(p)) => {
            if std::fs::metadata(&p).map_err(text)?.len() > 2_000_000 {
                return Err("profil trop volumineux".into());
            }
            String::from_utf8_lossy(&std::fs::read(&p).map_err(text)?).into_owned()
        }
        (None, None) => return Err("aucun profil à lire".into()),
    };
    mixxx_map::read(&content)
}

fn with_ext(p: &Path, exts: &[&str]) -> Result<PathBuf> {
    if !p.is_absolute() {
        return Err("chemin absolu attendu".into());
    }
    let good = p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)));
    Ok(if good { p.into() } else { PathBuf::from(format!("{}.{}", p.display(), exts[0])) })
}

impl App {
    pub fn call(self: &Arc<Self>, r: Request) -> Result<Value> {
        use Request as R;
        let unit = Ok(Value::Null);
        match r {
            R::State => Ok(json!({ "app": self.app_state(), "engine": self.engine_json(&self.engine.state()) })),
            R::Catalog => Ok(self.catalog()),
            R::Engine { cmds } => {
                if cmds.len() > 256 {
                    return Err("trop de commandes".into());
                }
                for c in cmds {
                    if let EngineCmd::Deck { deck, .. } = c {
                        check_deck(deck)?;
                    }
                    self.engine_cmd(c)?;
                }
                unit
            }
            R::Load { deck, id, play } => self.load_track(check_deck(deck)?, id, play).and(unit),
            R::Eject { deck } => self.eject(check_deck(deck)?).and(unit),
            R::Grid { deck, edit } => self.edit_grid(check_deck(deck)?, edit).and(unit),
            R::CueEdit { deck, kind, index, name, color } => {
                self.edit_cue(check_deck(deck)?, kind, index, name, color).and(unit)
            }
            R::LoopSave { deck, index } => self.save_loop(check_deck(deck)?, index).and(unit),
            R::LoopRecall { deck, index } => self.recall_loop(check_deck(deck)?, index).and(unit),
            R::LoopDelete { deck, index } => self.delete_loop(check_deck(deck)?, index).and(unit),
            R::FlipSave { deck, name } => self.save_flip(check_deck(deck)?, &name).and(unit),
            R::FlipLoad { deck, id } => self.load_flip(check_deck(deck)?, id).and(unit),
            R::FlipDelete { deck, id } => self.delete_flip(check_deck(deck)?, id).and(unit),

            R::Search { mut query } => {
                query.limit = query.limit.clamp(1, 1_000);
                ok(self.lib.search(&query).map_err(text)?)
            }
            R::Tracks { ids } => {
                ok(self.lib.tracks_by_ids(&ids.into_iter().take(2_000).collect::<Vec<_>>()).map_err(text)?)
            }
            R::Lyrics { id, online } => ok(self.lyrics(id, online)?),
            R::TrackFile { id } => {
                let path = PathBuf::from(self.lib.track(id).map_err(text)?.path);
                ok(json!({ "path": path, "here": path.is_file(), "stems": self.stems_kept(&path),
                    "twins": self.lib.twins(id).map_err(text)? }))
            }
            R::Refresh => self.refresh().and(unit),
            R::Browse { path } => ok(self.browse(path.as_deref())?),
            R::Track { id } => ok(self.lib.track(id).map_err(text)?),
            R::TrackDetails { id } => {
                let a = self.lib.analysis(id).map_err(text)?;
                Ok(json!({ "track": self.lib.track(id).map_err(text)?, "cues": self.lib.cues(id).map_err(text)?,
                    "sections": a.map(|a| a.sections).unwrap_or_default(),
                    "anchors": self.lib.grid(id).map_err(text)?.map(|g| g.anchors().to_vec()).unwrap_or_default() }))
            }
            R::TrackUpdate { id, patch, write_file } => self.update_track(id, &patch, write_file),
            R::TracksRemove { ids } => self.library_edit(|l| l.remove_tracks(&ids)),
            R::Crates => ok(self.lib.crates().map_err(text)?),
            R::CrateCreate { name, parent, rules } => {
                self.library_edit(|l| l.create_crate(&name, parent, rules.as_ref()))
            }
            R::CrateUpdate { id, name, rules, color } => {
                self.library_edit(|l| l.update_crate(id, name.as_deref(), rules.as_ref(), color.as_deref()))
            }
            R::CrateMove { id, parent, position } => self.library_edit(|l| l.move_crate(id, parent, position)),
            R::CrateDelete { id } => self.library_edit(|l| l.delete_crate(id)),
            R::CrateAdd { id, tracks } => self.library_edit(|l| l.crate_add(id, &tracks)),
            R::CrateRemove { id, tracks } => self.library_edit(|l| l.crate_remove(id, &tracks)),
            R::CrateReorder { id, tracks } => self.library_edit(|l| l.crate_reorder(id, &tracks)),
            R::RuleCount { rule } => ok(self.lib.count_rule(&rule).map_err(text)?),
            R::Facets => {
                Ok(json!({ "tags": self.lib.all_tags().map_err(text)?, "genres": self.lib.genres().map_err(text)?,
                "stats": self.lib.stats().map_err(text)? }))
            }
            R::Import { paths } => ok(self.import(paths, "import")?),
            R::Analyze { ids, unlock } => {
                if unlock {
                    ids.iter().try_for_each(|i| self.lib.unlock_analysis(*i)).map_err(text)?;
                }
                self.analyze_tracks(&ids, Priority::Urgent);
                unit
            }
            R::AnalyzeAll => {
                let ids = self.lib.unanalyzed().map_err(text)?;
                self.analyze_tracks(&ids, Priority::Normal);
                ok(ids.len())
            }
            R::AnalysisCancel => {
                self.cancel_analysis();
                unit
            }
            R::Duplicates => {
                let app = self.clone();
                let label = self.tr("Recherche de doublons", "Finding duplicates").to_string();
                ok(self.jobs.spawn(&self.bus, "duplicates", label, move |c| {
                    ok(app.lib.duplicates(&c.cancel, &|p| c.progress(p)).map_err(text)?)
                })?)
            }
            R::DuplicatesMerge { keep, others } => self.library_edit(|l| l.merge_duplicates(keep, &others)),
            R::OrganizePreview { ids, root, template } => {
                ok(self.lib.organize_preview(&ids, &root, &template).map_err(text)?)
            }
            R::OrganizeApply { ids, root, template } => {
                let app = self.clone();
                let label = self.tr("Rangement des fichiers", "Organizing files").to_string();
                ok(self.jobs.spawn(&self.bus, "organize", label, move |c| {
                    // Les destinations sont recalculées ici : l'aperçu affiché n'est pas une autorisation.
                    let m = app.lib.organize_preview(&ids, &root, &template).map_err(text)?;
                    let r = app.lib.organize_apply(&m, &root, &|n, t| c.steps(n, t)).map_err(text)?;
                    app.reload_paths();
                    ok(r)
                })?)
            }
            R::OrganizeBatches => ok(self.lib.organize_batches().map_err(text)?),
            R::OrganizeUndo { batch } => {
                let r = self.library_edit(|l| l.organize_undo(batch))?;
                self.reload_paths();
                Ok(r)
            }
            R::Relocate { roots } => {
                let app = self.clone();
                let label = self.tr("Recherche des fichiers déplacés", "Finding moved files").to_string();
                ok(self.jobs.spawn(&self.bus, "relocate", label, move |c| {
                    app.lib.check_missing().map_err(text)?;
                    ok(app.lib.relocate(&roots, &c.cancel).map_err(text)?)
                })?)
            }
            R::RelocateApply { moves } => self.library_edit(|l| l.apply_relocations(&moves)),
            R::ImportCollection { path } => ok(self.import_collection(path)?),
            R::DetectLibraries => ok(detect(&self.places())),
            R::Health => ok(self.lib.health().map_err(text)?),
            R::TagFixes => ok(self.lib.tag_fixes().map_err(text)?),
            R::TagFixesApply { items } => {
                let r = self.library_edit(|l| l.apply_tag_fixes(&items))?;
                self.reload_paths();
                Ok(r)
            }
            R::TagBatches => ok(self.lib.tag_batches().map_err(text)?),
            R::TagUndo { batch } => {
                let r = self.library_edit(|l| l.undo_tag_fixes(batch))?;
                self.reload_paths();
                Ok(r)
            }
            R::Albums => ok(self.lib.albums().map_err(text)?),
            R::ExportCrate { id, path, format } => self.export_crate(id, &path, format),
            R::ExportUsb { dir, crates } => {
                let app = self.clone();
                let label = self.tr("Export vers la clé USB", "Exporting to USB drive").to_string();
                ok(self.jobs.spawn(&self.bus, "usb", label, move |c| {
                    // Une clé doit tout contenir : les morceaux d'un serveur sont d'abord reçus en entier.
                    let _keep = app.fetch_crates(&crates, &c.cancel)?;
                    ok(app.lib.export_usb(&dir, &crates, &c.cancel, &|n, t| c.steps(n, t)).map_err(text)?)
                })?)
            }
            R::Sessions => ok(self.lib.sessions().map_err(text)?),
            R::SessionPlays { id } => ok(self.lib.plays(id).map_err(text)?),
            R::SessionExport { id, path, format } => self.export_session(id, &path, format),
            R::Backup => {
                let keep = self.settings.read().library.backups;
                ok(self.lib.backup(&self.paths.backups(), keep).map_err(text)?)
            }

            R::DocList { kind } => {
                check_kind(&kind)?;
                let v: Vec<Value> = self
                    .lib
                    .docs(&kind)
                    .map_err(text)?
                    .into_iter()
                    .filter_map(|(name, json, at)| {
                        Some(json!({ "name": name, "updatedAt": at, "data": serde_json::from_str::<Value>(&json).ok()? }))
                    })
                    .collect();
                ok(v)
            }
            R::DocGet { kind, name } => {
                check_kind(&kind)?;
                let j = self.lib.doc(&kind, &name).map_err(text)?.ok_or("document introuvable")?;
                serde_json::from_str(&j).map_err(text)
            }
            R::DocSave { kind, name, data } => {
                check_kind(&kind)?;
                let name = opendeck_library::validate::clean_text(&name, 80);
                if name.is_empty() {
                    return Err(self.tr("Donnez un nom.", "Enter a name.").into());
                }
                let data = check_doc(&kind, data)?;
                if data.len() > MAX_DOC {
                    return Err("document trop volumineux".into());
                }
                self.lib.save_doc(&kind, &name, &data).map_err(text)?;
                ok(name)
            }
            R::DocDelete { kind, name } => {
                check_kind(&kind)?;
                self.lib.delete_doc(&kind, &name).map_err(text).and(unit)
            }

            R::StemsStart { deck } => self.stems_start(check_deck(deck)?).and(unit),
            R::StemsInfo => Ok(self.stems_info()),
            R::StemsMeasure => ok(self.stems_measure()?),
            R::StemsInstall { model } => ok(self.stems_install(&model)?),
            R::StemsRemove { model } => self.stems_remove(&model).and(unit),
            R::StemsPrepare { ids } => ok(self.stems_prepare(ids)?),
            R::StemsPurge => ok(self.stems.purge(0)),
            R::SamplerLoad { bank, slot, path, track } => {
                let (path, bpm, name) = match (path, track) {
                    (_, Some(id)) => {
                        let t = self.lib.track(id).map_err(text)?;
                        (self.whole_file(&t)?, t.bpm.unwrap_or(0.0), t.title)
                    }
                    (Some(p), None) => {
                        let n = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        (p, 0.0, n)
                    }
                    _ => return Err("aucun son indiqué".into()),
                };
                self.sampler_load(bank, slot, &path, bpm, &name).and(unit)
            }
            R::SamplerCapture { deck, bank, slot } => self.sampler_capture(check_deck(deck)?, bank, slot).and(unit),
            R::SamplerClear { bank, slot } => self.sampler_clear(bank, slot).and(unit),
            R::SamplerEdit { bank, slot, name, color } => self.sampler_edit(bank, slot, name, color).and(unit),

            R::Suggest { id, limit, crate_id } => {
                let on_decks: Vec<i64> =
                    self.decks.lock().iter().filter_map(|d| d.track.as_ref().map(|t| t.id)).collect();
                ok(self.suggest(id, limit, &on_decks, crate_id)?)
            }
            R::Compare { a, b } => {
                let (a, b) = (self.lib.track(a).map_err(text)?, self.lib.track(b).map_err(text)?);
                let (parts, shift) = crate::suggest::compare(&a, &b);
                let w = self.settings.read().automix.weights;
                Ok(json!({ "parts": parts, "score": crate::suggest::score(&parts, &w), "tempoShift": shift }))
            }
            R::AutomixAdd { ids, at } => self.automix_add(&ids, at).and(unit),
            R::AutomixRemove { uid } => {
                self.automix_edit(|a| {
                    let n = a.queue.len();
                    a.queue.retain(|i| i.uid != uid);
                    n != a.queue.len()
                });
                unit
            }
            R::AutomixMove { uid, to } => {
                self.automix_edit(|a| a.move_item(uid, to));
                unit
            }
            R::AutomixClear => {
                self.automix_edit(|a| !std::mem::take(&mut a.queue).is_empty());
                unit
            }
            R::AutomixSet { on } => self.automix_set(on).and(unit),
            R::AutomixNext => self.automix_next().and(unit),
            R::AutomixSort { by } => self.automix_sort(by).and(unit),
            R::AutomixSkip => {
                self.automix_skip();
                unit
            }

            R::RecordStart { format, split } => self.record_start(format, split).and(unit),
            R::RecordStop => ok(self.record_stop()?),
            R::BroadcastStart => self.broadcast_start().and(unit),
            R::BroadcastStop => {
                self.broadcast_stop();
                unit
            }
            R::TimelineBuild { name, ids, beats, style } => ok(self.timeline_build(&name, &ids, beats, style)?),
            R::TimelineTransition { project, from, to, beats, style } => {
                let mut p = project.sanitized()?;
                if !p.auto_transition(from, to, beats, style) {
                    return Err(self.tr("Analysez d'abord ces morceaux.", "Analyze these tracks first.").into());
                }
                ok(p.sanitized()?)
            }
            R::TimelinePlay { project, from } => self.timeline_play(project, from).and(unit),
            R::TimelineStop => {
                self.timeline_stop();
                unit
            }
            R::TimelineExport { project, format, dir } => ok(self.timeline_export(project, format, dir)?),
            R::PreviewTrack { id, from } => self.preview_track(id, from).and(unit),
            R::PreviewStop => {
                self.preview_stop();
                unit
            }

            R::Settings { patch } => ok(self.update_settings(patch)?),
            R::SecretSet { name, value } => ok(self.set_secret(&name, &value)?),
            R::Secrets => ok(self.secrets.present()),
            R::CloudPush => ok(self.cloud_push()?),
            R::CloudList => ok(self.cloud_list()?),
            R::CloudRestore { name } => ok(self.cloud_restore(name)?),
            R::CloudPushFiles { crates } => ok(self.cloud_push_files(crates)?),
            R::CloudPullFiles => ok(self.cloud_pull_files()?),
            R::PortalOpen { remote } => self.portal_open(self.options.virtual_audio, remote),
            R::PortalClose => {
                self.portal_close();
                unit
            }

            R::Sources => Ok(self.sources_view()),
            R::SourceBrowse { source, list, text, cursor } => {
                ok(self.source_browse(source, Browse { list, text, cursor })?)
            }
            R::SourceMatch { source, tracks } => ok(self.source_match(source, &tracks)?),
            R::SourceConnect { source } => self.source_connect(source),
            R::SourceDisconnect { source } => self.source_disconnect(source).and(unit),
            R::SourceLoad { source, track, deck, play } => {
                self.source_load(source, &track, check_deck(deck)?, play).and(unit)
            }
            R::SourceAdd { source, tracks, crate_id } => ok(self.source_add(source, &tracks, crate_id)?),
            R::SourceFetch { source, tracks } => ok(self.source_fetch(source, tracks)?),
            R::SourceClip { source, id } => self.source_clip(source, &id).and(unit),
            R::SourceSync { source, list, name } => ok(self.source_sync(source, list, &name)?),
            R::Wanted => self.wanted_list(),
            R::WantedAdd { source, tracks } => ok(self.wanted_add(source, &tracks)?),
            R::WantedRemove { ids } => self.library_edit(|l| l.unwish(&ids)),
            R::WantedExport { path } => {
                let p = with_ext(&path, &["csv", "m3u8"])?;
                let n = self.wanted_export(&p)?;
                Ok(json!({ "path": p, "tracks": n }))
            }
            R::ListImport { path } => ok(self.list_import(path)?),
            R::OpenLink { url } => self.open_link(&url).and(unit),

            R::AudioDevices => ok(crate::audio::list_devices()),
            R::AudioPanel { id } => crate::audio::control_panel(&id).and(unit),
            R::DvsTimecode { path, minutes } => ok(self.write_timecode(with_ext(&path, &["wav"])?, minutes)?),
            R::HwLearn { on, need } => self.hub_ok(HubCmd::Learn(on.then_some(need))),
            R::HwUsb => {
                let answer = self.hub.lock().as_ref().map(|h| h.hid_devices());
                ok(answer.and_then(|a| a.recv_timeout(Duration::from_secs(5)).ok()).unwrap_or_default())
            }
            R::HwProfile { name } => {
                let own = self.settings.read().profiles.iter().find(|p| p.name == name).cloned();
                let given = || builtin::models().iter().find(|m| m.profile.name == name).map(|m| m.profile.clone());
                ok(own.or_else(given))
            }
            R::HwMonitor { on, quiet } => {
                self.hub_send(HubCmd::Quiet(on && quiet));
                self.hub_ok(HubCmd::Monitor(on))
            }
            R::HwSimulator { transport } => self.hub_ok(HubCmd::Simulator(transport)),
            R::HwSimState => Ok(self.hw.lock().sim.clone()),
            R::HwSim { input } => self.hub_ok(HubCmd::Sim(input)),
            R::HwLamp { device, source, value } => {
                self.hub_ok(HubCmd::Lamp { device, light: source.map(|s| (s, value)) })
            }
            R::HwPlug { name } => {
                *self.plug.lock() = None;
                let new = name.and_then(|n| self.plug_controller(&n));
                *self.plug.lock() = new;
                unit
            }
            R::HwMidi { bytes } => {
                let g = self.plug.lock();
                let p = g.as_ref().ok_or("aucun contrôleur simulé")?;
                bytes.into_iter().for_each(|b| p.send(b));
                ok(p.received())
            }
            R::HwRescan => self.hub_ok(HubCmd::Rescan),
            R::ProfileRead { text, path } => ok(read_profile(text, path)?),
            R::Diagnostic => self.diagnostic(),
            R::DiagnosticSave { path } => {
                let p = with_ext(&path, &["json"])?;
                let j = serde_json::to_string_pretty(&self.diagnostic()?).map_err(text)?;
                std::fs::write(&p, j).map_err(text)?;
                ok(p)
            }
            R::SelfTest => ok(crate::diag::self_test(self.engine.sample_rate())),
            R::JobCancel { id } => {
                self.jobs.cancel(id);
                unit
            }
        }
    }

    pub fn blob(self: &Arc<Self>, r: BlobRequest) -> Result<Option<Blob>> {
        let raw = |b: Vec<u8>| Blob { mime: "application/octet-stream", bytes: b };
        Ok(match r {
            BlobRequest::Waveform { id, overview } => {
                self.lib.waveform(id, overview).map_err(text)?.filter(|w| !w.is_empty()).map(raw)
            }
            BlobRequest::Cover { id } => {
                let t = self.lib.track(id).map_err(text)?;
                // Seules les images dont le contenu est reconnu sortent d'ici : jamais de SVG ni de HTML.
                cover(Path::new(&t.path)).and_then(|(_, b)| image_mime(&b).map(|mime| Blob { mime, bytes: b }))
            }
            BlobRequest::Video { deck } => {
                self.video_frame(check_deck(deck)?)?.map(|b| Blob { mime: "image/jpeg", bytes: b.to_vec() })
            }
            BlobRequest::Cdg { deck } => Some(raw(self.cdg_bytes(check_deck(deck)?)?)),
            BlobRequest::SourceCover { source, reference } => {
                let b = self.source_cover(source, &reference)?;
                image_mime(&b).map(|mime| Blob { mime, bytes: b })
            }
        })
    }

    fn hub_ok(&self, c: HubCmd) -> Result<Value> {
        self.hub_send(c);
        Ok(Value::Null)
    }

    /// Modification de la bibliothèque, puis avertissement de toutes les vues ouvertes.
    fn library_edit<T: Serialize>(
        &self,
        f: impl FnOnce(&opendeck_library::Library) -> opendeck_library::Result<T>,
    ) -> Result<Value> {
        let v = f(&self.lib).map_err(text)?;
        self.bus.emit(&Event::Library);
        ok(v)
    }

    /// Données statiques décrivant ce que le moteur sait faire.
    fn catalog(&self) -> Value {
        let fx: Vec<Value> = PRESETS
            .iter()
            .map(|p| json!({ "id": p.id, "name": p.name, "category": p.category, "setup": p.setup, "params": param_names(p.setup.kind) }))
            .collect();
        let controllers: Vec<Value> =
            builtin::recognised().iter().map(|(maker, name)| json!({ "maker": maker, "name": name })).collect();
        json!({ "fx": fx, "drums": DRUM_NAMES, "synths": PATCHES.map(|p| p.name), "pattern": { "tracks": TRACKS, "steps": STEPS, "count": PATTERNS },
            "mk2": layout(), "controllers": controllers, "ffmpeg": opendeck_engine::decode::ffmpeg_path().is_some(),
            "hardware": cfg!(feature = "hardware"), "paths": { "recordings": self.paths.recordings(), "music": self.paths.music } })
    }

    fn update_track(self: &Arc<Self>, id: i64, patch: &TrackPatch, write_file: bool) -> Result<Value> {
        let t = self.lib.update_track(id, patch).map_err(text)?;
        {
            let mut g = self.decks.lock();
            g.iter_mut().filter_map(|d| d.track.as_mut()).filter(|x| x.id == id).for_each(|x| *x = t.clone());
        }
        self.touch();
        self.bus.emit(&Event::Library);
        if write_file {
            let e = TagEdit {
                title: patch.title.clone(),
                artist: patch.artist.clone(),
                album: patch.album.clone(),
                genre: patch.genre.clone(),
                year: patch.year,
                comment: patch.comment.clone(),
                label: patch.label.clone(),
                remixer: patch.remixer.clone(),
                bpm: None,
                key: patch.key.clone(),
            };
            write_tags(Path::new(&t.path), &e).map_err(|e| {
                format!(
                    "{} : {e}",
                    self.tr(
                        "Modifié dans la bibliothèque, mais pas dans le fichier",
                        "Saved in the library but not in the file"
                    )
                )
            })?;
        }
        ok(t)
    }

    /// Après un déplacement de fichiers, les decks montrent le nouveau chemin.
    fn reload_paths(&self) {
        for d in self.decks.lock().iter_mut() {
            if let Some(t) = &mut d.track
                && let Ok(n) = self.lib.track(t.id)
            {
                *t = n;
            }
        }
        self.touch();
        self.bus.emit(&Event::Library);
    }

    pub(crate) fn crate_tracks(&self, id: Option<i64>) -> Result<Vec<Track>> {
        let sort = match id {
            Some(i) if self.lib.crate_by_id(i).map_err(text)?.rules.is_none() => SortKey::Position,
            _ => SortKey::Artist,
        };
        let mut out: Vec<Track> = vec![];
        loop {
            let q = Query { crate_id: id, sort, offset: out.len() as u32, limit: 1_000, ..Default::default() };
            let p = self.lib.search(&q).map_err(text)?;
            let end = p.tracks.is_empty();
            out.extend(p.tracks);
            if end || out.len() as u64 >= p.total {
                return Ok(out);
            }
        }
    }

    pub fn export_crate(&self, id: Option<i64>, path: &Path, f: ListFormat) -> Result<Value> {
        let tracks = self.crate_tracks(id)?;
        let name = match id {
            Some(i) => self.lib.crate_by_id(i).map_err(text)?.name,
            None => "OpenDeck Pro".into(),
        };
        let p = match f {
            ListFormat::M3u8 => {
                let p = with_ext(path, &["m3u8", "m3u"])?;
                let v: Vec<(Track, PathBuf)> = tracks.iter().map(|t| (t.clone(), PathBuf::from(&t.path))).collect();
                m3u::write(&p, &v, None).map_err(text)?;
                p
            }
            ListFormat::Rekordbox => {
                let p = with_ext(path, &["xml"])?;
                let lists = vec![(name, tracks.iter().map(|t| t.id).collect())];
                rekordbox::write(&self.lib, &p, &tracks, &lists, &|t| PathBuf::from(&t.path)).map_err(text)?;
                p
            }
            ListFormat::Traktor => {
                let p = with_ext(path, &["nml"])?;
                let lists = [(name, tracks.iter().map(|t| t.id).collect())];
                traktor::write(&self.lib, &p, &tracks, &lists).map_err(text)?;
                p
            }
            ListFormat::Serato => {
                if !path.is_absolute() || !path.is_dir() {
                    return Err(self.tr("Choisissez un dossier.", "Choose a folder.").into());
                }
                let paths: Vec<PathBuf> = tracks.iter().map(|t| PathBuf::from(&t.path)).collect();
                serato::write_crate(path, &name, &paths).map_err(text)?
            }
            ListFormat::Cue => {
                let p = with_ext(path, &["cue"])?;
                cue::write(&p, &name, &tracks).map_err(text)?;
                p
            }
            _ => {
                let rows: Vec<TracklistRow> = tracks
                    .iter()
                    .map(|t| TracklistRow {
                        sec: None,
                        artist: t.artist.clone(),
                        title: t.title.clone(),
                        bpm: t.bpm,
                        key: t.camelot.clone(),
                        label: t.label.clone(),
                    })
                    .collect();
                write_tracklist(path, &rows, &name, f)?
            }
        };
        Ok(json!({ "path": p, "tracks": tracks.len() }))
    }

    fn export_session(&self, id: i64, path: &Path, f: ListFormat) -> Result<Value> {
        let plays = self.lib.plays(id).map_err(text)?;
        let start = plays.first().map_or(0, |p| p.played_at);
        let s = self.lib.sessions().map_err(text)?.into_iter().find(|s| s.id == id).ok_or("session introuvable")?;
        let rows: Vec<TracklistRow> = plays
            .into_iter()
            .map(|p| {
                let t = p.track_id.and_then(|i| self.lib.track(i).ok());
                TracklistRow {
                    sec: Some((p.played_at - start) as f64),
                    artist: p.artist,
                    title: p.title,
                    bpm: t.as_ref().and_then(|t| t.bpm),
                    key: t.as_ref().and_then(|t| t.camelot.clone()),
                    label: t.map(|t| t.label).unwrap_or_default(),
                }
            })
            .collect();
        // Une soirée sans nom prend celui choisi pour le fichier.
        let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let p = write_tracklist(path, &rows, if s.name.is_empty() { &stem } else { &s.name }, f)?;
        Ok(json!({ "path": p, "tracks": rows.len() }))
    }

    /// Dossiers habituels du système, et racines des disques branchés.
    fn places(&self) -> Places {
        let Some(u) = directories::UserDirs::new() else { return Places::default() };
        let b = directories::BaseDirs::new();
        let list = |p: &str| -> Vec<PathBuf> {
            std::fs::read_dir(p).map(|r| r.flatten().map(|e| e.path()).take(32).collect()).unwrap_or_default()
        };
        let drives = if cfg!(windows) {
            ('D'..='Z').map(|l| PathBuf::from(format!("{l}:\\"))).filter(|p| p.is_dir()).collect()
        } else if cfg!(target_os = "macos") {
            list("/Volumes")
        } else {
            let user = u.home_dir().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            [list(&format!("/media/{user}")), list(&format!("/run/media/{user}"))].concat()
        };
        Places {
            home: u.home_dir().into(),
            documents: u.document_dir().map(Path::to_path_buf),
            music: u.audio_dir().map(Path::to_path_buf),
            data: b.map(|b| vec![b.data_dir().into(), b.data_local_dir().into()]).unwrap_or_default(),
            drives,
        }
    }

    /// Reconnaît rekordbox (XML), Traktor (NML), Serato (`_Serato_`), VirtualDJ, Mixxx, Engine DJ, CUE et M3U.
    pub fn import_collection(self: &Arc<Self>, path: PathBuf) -> Result<u64> {
        let app = self.clone();
        let label = self.tr("Import de collection", "Importing collection").to_string();
        self.jobs.spawn(&self.bus, "collection", label, move |_| {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
            let (f, source) = if path.is_dir() {
                let inner = path.join("_Serato_");
                (serato::read_library(if inner.is_dir() { &inner } else { &path }).map_err(text)?, "serato")
            } else {
                match ext.as_str() {
                    // Deux logiciels exportent du XML : c'est la racine du fichier qui tranche.
                    "xml" => match virtualdj::read(&path) {
                        Ok(f) => (f, "virtualdj"),
                        Err(_) => (rekordbox::read(&path).map_err(text)?, "rekordbox"),
                    },
                    "sqlite" => (mixxx::read(&path).map_err(text)?, "mixxx"),
                    "db" => (engine_dj::read(&path).map_err(text)?, "enginedj"),
                    "nml" => (traktor::read(&path).map_err(text)?, "traktor"),
                    "cue" => (cue::read(&path).map_err(text)?, "cue"),
                    "m3u" | "m3u8" => {
                        let paths = m3u::read(&path).map_err(text)?;
                        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let list =
                            opendeck_library::interop::ForeignList { folders: vec![], name, paths: paths.clone() };
                        app.lib.import(&paths, "m3u", &AtomicBool::new(false), &|_, _| {}).map_err(text)?;
                        (opendeck_library::interop::ForeignLibrary { tracks: vec![], lists: vec![list] }, "m3u")
                    }
                    _ => return Err("format non reconnu : rekordbox (XML), Traktor (NML), Serato (dossier _Serato_), VirtualDJ (database.xml), Mixxx (mixxxdb.sqlite), Engine DJ (m.db), CUE ou M3U".into()),
                }
            };
            let r = app.lib.import_foreign(&f, source).map_err(text)?;
            if app.settings.read().library.analyze_new {
                let ids = app.lib.unanalyzed().map_err(text)?;
                app.analyze_tracks(&ids, Priority::Normal);
            }
            app.settle_wanted();
            app.bus.emit(&Event::Library);
            ok(r)
        })
    }
}

fn write_tracklist(path: &Path, rows: &[TracklistRow], title: &str, f: ListFormat) -> Result<PathBuf> {
    let kind = f.tracklist().ok_or("ce format ne convient pas à une tracklist")?;
    let ext: &[&str] = match kind {
        TracklistFormat::Txt => &["txt"],
        TracklistFormat::Markdown => &["md"],
        TracklistFormat::Csv => &["csv"],
        TracklistFormat::Json => &["json"],
    };
    let p = with_ext(path, ext)?;
    std::fs::write(&p, tracklist(rows, title, kind).map_err(text)?).map_err(text)?;
    Ok(p)
}

fn check_kind(k: &str) -> Result<()> {
    if DOC_KINDS.contains(&k) { Ok(()) } else { Err("type de document inconnu".into()) }
}

/// Relit le document avec son vrai type quand il en a un : rien d'invalide n'est enregistré.
fn check_doc(kind: &str, v: Value) -> Result<String> {
    use opendeck_engine::fx::FxSetup;
    let v = match kind {
        "fxPreset" => json!(serde_json::from_value::<FxSetup>(v).map_err(text)?),
        "fxChain" => json!(serde_json::from_value::<[FxSetup; 3]>(v).map_err(text)?),
        "timeline" => json!(serde_json::from_value::<Project>(v).map_err(text)?.sanitized()?),
        "smartRule" => json!(serde_json::from_value::<Rule>(v).map_err(text)?),
        _ => v,
    };
    serde_json::to_string(&v).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_strict() {
        let p = |s: &str| serde_json::from_str::<Request>(s);
        assert!(p(r#"{"op":"load","deck":0,"id":3}"#).is_ok());
        assert!(p(r#"{"op":"load","deck":0,"id":3,"shell":"rm"}"#).is_err());
        assert!(p(r#"{"op":"exec","cmd":"ls"}"#).is_err());
        assert!(p(r#"{"op":"engine","cmds":[{"target":"deck","deck":0,"cmd":{"t":"play"}}]}"#).is_ok());
        assert!(p(r#"{"op":"grid","deck":1,"edit":{"edit":"bpm","bpm":124.5}}"#).is_ok());
    }

    #[test]
    fn exports_keep_their_extension() {
        let abs = |p: &str| PathBuf::from(if cfg!(windows) { format!("C:{p}") } else { p.into() });
        assert_eq!(with_ext(&abs("/a/b"), &["csv"]).unwrap(), abs("/a/b.csv"));
        assert_eq!(with_ext(&abs("/a/b.M3U"), &["m3u8", "m3u"]).unwrap(), abs("/a/b.M3U"));
        assert_eq!(with_ext(&abs("/home/u/.bashrc"), &["json"]).unwrap(), abs("/home/u/.bashrc.json"));
        assert!(with_ext(Path::new("b.csv"), &["csv"]).is_err());
    }

    #[test]
    fn internal_documents_are_out_of_reach() {
        assert!(check_kind("state").is_err() && check_kind("timeline").is_ok());
        assert!(check_doc("fxPreset", json!({ "kind": "nope" })).is_err());
    }
}
