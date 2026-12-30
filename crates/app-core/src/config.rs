//! Dossiers de l'application et réglages persistants.

use std::path::{Path, PathBuf};

use opendeck_analyzer::TempoOptions;
use opendeck_engine::commands::{ColorMode, CrossSide, InSource, OutSource};
use opendeck_engine::encode::AudioFormat;
use opendeck_engine::timeline::TransitionStyle;
use opendeck_hardware::mk2::Mk2Config;
use opendeck_hardware::{InputPrefs, Profile};
use opendeck_stems::Provider;
use serde::{Deserialize, Serialize};

use crate::audio::DeviceConfig;

#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    /// Enregistrements, exports, fichiers reçus par le portail.
    pub music: PathBuf,
}

impl Paths {
    /// Emplacements standards du système.
    pub fn discover() -> Option<Self> {
        let d = directories::ProjectDirs::from("org", "OpenDeck", "OpenDeckPro")?;
        let u = directories::UserDirs::new()?;
        let music = u.audio_dir().map_or_else(|| u.home_dir().join("Music"), Path::to_path_buf).join("OpenDeck");
        Some(Self {
            data: d.data_dir().into(),
            cache: d.cache_dir().into(),
            logs: d.data_local_dir().join("logs"),
            music,
        })
    }

    /// Tout dans un seul dossier (mode portable, tests).
    pub fn within(root: &Path) -> Self {
        Self { data: root.join("data"), cache: root.join("cache"), logs: root.join("logs"), music: root.join("music") }
    }

    pub fn create(&self) -> std::io::Result<()> {
        [&self.data, &self.cache, &self.logs, &self.music].into_iter().try_for_each(std::fs::create_dir_all)
    }
    pub fn database(&self) -> PathBuf {
        self.data.join("bibliotheque.db")
    }
    pub fn backups(&self) -> PathBuf {
        self.data.join("sauvegardes")
    }
    pub fn samples(&self) -> PathBuf {
        self.data.join("samples")
    }
    pub fn models(&self) -> PathBuf {
        self.data.join("modeles")
    }
    pub fn runtime(&self) -> PathBuf {
        self.data.join("onnxruntime")
    }
    pub fn lyrics(&self) -> PathBuf {
        self.data.join("paroles")
    }
    pub fn stems(&self) -> PathBuf {
        self.cache.join("stems")
    }
    pub fn recordings(&self) -> PathBuf {
        self.music.join("Enregistrements")
    }
    pub fn inbox(&self) -> PathBuf {
        self.music.join("Reçus")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Fr,
    En,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeckPrefs {
    pub keylock: bool,
    /// Calage des sauts, boucles et samples de tous les decks, en temps ; 0 = tout part à l'appui.
    pub grid_step: f32,
    pub auto_gain: bool,
    /// Place le point CUE sur le premier son audible quand le morceau n'en a pas.
    pub auto_cue: bool,
    /// Refuse de remplacer un morceau en cours de lecture.
    pub lock_playing: bool,
    /// Plage du pitch de chaque deck, en pour cent.
    pub pitch_range: [f64; 4],
    pub assign: [CrossSide; 4],
    pub color_mode: ColorMode,
    pub start_time: f32,
    pub brake_time: f32,
}

impl Default for DeckPrefs {
    fn default() -> Self {
        Self {
            keylock: true,
            grid_step: 0.0,
            auto_gain: true,
            auto_cue: true,
            lock_playing: true,
            pitch_range: [10.0; 4],
            assign: [CrossSide::A, CrossSide::B, CrossSide::A, CrossSide::B],
            color_mode: ColorMode::Filter,
            start_time: 0.0,
            brake_time: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MixerPrefs {
    pub curve: f32,
    pub master_db: f32,
    pub booth_db: f32,
    pub phones_db: f32,
    pub phones_mix: f32,
    pub ceiling_db: f32,
    pub maximizer_db: f32,
    pub talkover_db: f32,
    pub mic_gain_db: f32,
    pub mic_eq: [f32; 3],
    pub mic_reverb: f32,
    pub mic_gate_db: f32,
    pub outputs: Vec<OutSource>,
    pub inputs: Vec<InSource>,
}

impl Default for MixerPrefs {
    fn default() -> Self {
        Self {
            curve: 0.3,
            master_db: 0.0,
            booth_db: 0.0,
            phones_db: 0.0,
            phones_mix: 0.0,
            ceiling_db: -0.3,
            maximizer_db: 0.0,
            talkover_db: -12.0,
            mic_gain_db: 0.0,
            mic_eq: [0.0; 3],
            mic_reverb: 0.0,
            mic_gate_db: -50.0,
            outputs: vec![OutSource::Master, OutSource::Phones, OutSource::Booth, OutSource::None],
            inputs: vec![InSource::Mic, InSource::None],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryPrefs {
    pub watch: Vec<PathBuf>,
    pub template: String,
    pub organize_root: Option<PathBuf>,
    /// Range les nouveaux fichiers des dossiers surveillés dès leur analyse.
    pub organize_new: bool,
    /// Analyse automatiquement ce qui est ajouté.
    pub analyze_new: bool,
    /// Analyse le reste de la bibliothèque quand rien n'est joué.
    pub analyze_idle: bool,
    pub workers: usize,
    pub tempo: TempoOptions,
    pub backups: usize,
    pub sessions: i64,
    /// Cherche sur internet les paroles absentes du disque. Le titre et l'artiste partent alors chez LRCLIB.
    pub lyrics_online: bool,
}

impl Default for LibraryPrefs {
    fn default() -> Self {
        Self {
            watch: vec![],
            template: opendeck_library::organize::DEFAULT_TEMPLATE.into(),
            organize_root: None,
            organize_new: false,
            analyze_new: true,
            analyze_idle: true,
            workers: 2,
            tempo: TempoOptions::default(),
            backups: 10,
            sessions: 500,
            lyrics_online: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StemQuality {
    /// Rapide en direct si l'ordinateur est juste, maximale pour la préparation.
    #[default]
    Auto,
    Fast,
    Max,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StemPrefs {
    pub model: String,
    pub provider: Provider,
    pub threads: usize,
    /// Sépare chaque morceau dès son chargement.
    pub auto: bool,
    pub cache_mb: u64,
    pub quality: StemQuality,
    /// Variante d'ONNX Runtime installée par l'application ; `auto` prend la meilleure pour cet ordinateur.
    pub runtime: String,
    /// Bibliothèque ONNX Runtime fournie par l'utilisateur.
    pub library: Option<PathBuf>,
    pub mirror: Option<String>,
}

impl Default for StemPrefs {
    fn default() -> Self {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get());
        Self {
            model: opendeck_stems::catalog::recommended(n).id.into(),
            provider: Provider::Auto,
            threads: (n / 2).clamp(1, 8),
            auto: false,
            cache_mb: 8_192,
            quality: StemQuality::Auto,
            runtime: "auto".into(),
            library: None,
            mirror: None,
        }
    }
}

/// Poids des critères de suggestion, 0 à 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Weights {
    pub key: f32,
    pub bpm: f32,
    pub energy: f32,
    pub genre: f32,
    pub mood: f32,
    pub vocal: f32,
}

impl Default for Weights {
    fn default() -> Self {
        Self { key: 1.0, bpm: 1.0, energy: 0.6, genre: 0.5, mood: 0.3, vocal: 0.3 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomixPrefs {
    pub style: TransitionStyle,
    pub beats: f64,
    /// Remplit la file avec des suggestions quand elle se vide.
    pub endless: bool,
    /// Remet en fin de file chaque titre qui en sort.
    pub repeat: bool,
    /// Rend son tempo d'origine au morceau entrant après la transition.
    pub restore_tempo: bool,
    pub weights: Weights,
}

impl Default for AutomixPrefs {
    fn default() -> Self {
        Self {
            style: TransitionStyle::BassSwap,
            beats: 32.0,
            endless: false,
            repeat: false,
            restore_tempo: true,
            weights: Weights::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordPrefs {
    pub dir: Option<PathBuf>,
    pub format: AudioFormat,
    pub split: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Icecast,
    Shoutcast,
}

/// Le mot de passe n'est pas ici : il est dans le trousseau du système.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BroadcastPrefs {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub mount: String,
    pub user: String,
    pub name: String,
    pub genre: String,
    pub mp3: bool,
    pub public: bool,
}

impl Default for BroadcastPrefs {
    fn default() -> Self {
        Self {
            protocol: Protocol::Icecast,
            host: String::new(),
            port: 8_000,
            tls: false,
            mount: "/live".into(),
            user: "source".into(),
            name: "OpenDeck Pro".into(),
            genre: String::new(),
            mp3: false,
            public: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudKind {
    #[default]
    Off,
    /// Dossier réseau ou dossier synchronisé (Nextcloud, Syncthing…).
    Folder,
    Webdav,
    S3,
}

/// Mots de passe, clés et phrase secrète : trousseau du système uniquement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CloudPrefs {
    pub kind: CloudKind,
    pub folder: Option<PathBuf>,
    pub url: String,
    pub user: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    /// Chiffre tout avant l'envoi (ChaCha20-Poly1305, clé dérivée par Argon2id).
    pub encrypt: bool,
    pub keep: usize,
}

impl Default for CloudPrefs {
    fn default() -> Self {
        Self {
            kind: CloudKind::Off,
            folder: None,
            url: String::new(),
            user: String::new(),
            bucket: String::new(),
            region: "us-east-1".into(),
            prefix: "opendeck".into(),
            encrypt: true,
            keep: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerKind {
    #[default]
    Off,
    /// Navidrome, Airsonic, Gonic, Ampache…
    Subsonic,
    Jellyfin,
}

/// Serveur de musique personnel. Le mot de passe est dans le trousseau du système.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerPrefs {
    pub kind: ServerKind,
    pub url: String,
    pub user: String,
}

/// Services de musique et dossier WebDAV. Les identifiants d'application sont ceux que l'utilisateur a créés
/// chez Spotify et SoundCloud ; mots de passe et jetons restent dans le trousseau du système.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourcesPrefs {
    pub spotify_client: String,
    pub soundcloud_client: String,
    pub deezer: bool,
    /// Numéro du profil public dont les playlists sont affichées.
    pub deezer_profile: String,
    pub dav_url: String,
    pub dav_user: String,
    /// Place accordée aux morceaux lus depuis un serveur.
    pub cache_mb: u64,
}

impl Default for SourcesPrefs {
    fn default() -> Self {
        Self {
            spotify_client: String::new(),
            soundcloud_client: String::new(),
            deezer: false,
            deezer_profile: String::new(),
            dav_url: String::new(),
            dav_user: String::new(),
            cache_mb: 8_192,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DmxMode {
    #[default]
    BeatChase,
    Energy,
    /// Couleur fixe, intensité sur le niveau de sortie.
    Pulse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DmxPrefs {
    pub enabled: bool,
    /// Adresse IPv4 du nœud Art-Net.
    pub target: String,
    pub universe: u16,
    pub mode: DmxMode,
    pub color: [u8; 3],
    /// Projecteurs RVB : première adresse (1 à 510) de chacun.
    pub fixtures: Vec<u16>,
    pub brightness: f32,
}

impl Default for DmxPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            target: "127.0.0.1".into(),
            universe: 0,
            mode: DmxMode::BeatChase,
            color: [0, 229, 255],
            fixtures: vec![1, 4, 7, 10],
            brightness: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PortalPrefs {
    pub minutes: u32,
    pub max_mb: u64,
    /// Durée d'ouverture de la télécommande : une soirée entière.
    pub remote_hours: u32,
}

impl Default for PortalPrefs {
    fn default() -> Self {
        Self { minutes: 15, max_mb: 1_024, remote_hours: 8 }
    }
}

/// Comportement commun à tous les contrôleurs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ControllerPrefs {
    #[serde(flatten)]
    pub input: InputPrefs,
    /// Guide de calage au tempo, à l'écran et sur les flèches du contrôleur.
    pub guide: bool,
}

impl Default for ControllerPrefs {
    fn default() -> Self {
        Self { input: InputPrefs::default(), guide: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub lang: Lang,
    pub audio: DeviceConfig,
    pub decks: DeckPrefs,
    pub mixer: MixerPrefs,
    pub controllers: ControllerPrefs,
    pub mk2: Mk2Config,
    pub profiles: Vec<Profile>,
    pub library: LibraryPrefs,
    pub stems: StemPrefs,
    pub automix: AutomixPrefs,
    pub record: RecordPrefs,
    pub broadcast: BroadcastPrefs,
    pub cloud: CloudPrefs,
    pub server: ServerPrefs,
    pub sources: SourcesPrefs,
    pub portal: PortalPrefs,
    pub dmx: DmxPrefs,
    /// Préférences propres à l'interface (thème, disposition, raccourcis), opaques pour le cœur.
    pub ui: serde_json::Map<String, serde_json::Value>,
}

fn fix(v: &mut f32, lo: f32, hi: f32, default: f32) {
    *v = if v.is_finite() { v.clamp(lo, hi) } else { default };
}

/// Texte sans caractère de contrôle : ces valeurs partent dans des en-têtes HTTP ou des chemins.
fn line(s: &mut String, max: usize) {
    *s = s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string();
}

impl Settings {
    /// Borne toutes les valeurs venant de l'interface, d'un fichier ou d'une ancienne version.
    pub fn sanitized(mut self) -> Self {
        let d = &mut self.decks;
        d.grid_step = if d.grid_step >= 1.0 / 16.0 { d.grid_step.min(1.0) } else { 0.0 };
        for r in &mut d.pitch_range {
            *r = if r.is_finite() { r.clamp(1.0, 100.0) } else { 10.0 };
        }
        fix(&mut d.start_time, 0.0, 10.0, 0.0);
        fix(&mut d.brake_time, 0.0, 10.0, 0.0);
        let m = &mut self.mixer;
        fix(&mut m.curve, 0.0, 1.0, 0.3);
        fix(&mut m.master_db, -60.0, 12.0, 0.0);
        fix(&mut m.booth_db, -60.0, 12.0, 0.0);
        fix(&mut m.phones_db, -60.0, 12.0, 0.0);
        fix(&mut m.phones_mix, 0.0, 1.0, 0.0);
        fix(&mut m.ceiling_db, -12.0, 0.0, -0.3);
        fix(&mut m.maximizer_db, 0.0, 12.0, 0.0);
        fix(&mut m.talkover_db, -40.0, 0.0, -12.0);
        fix(&mut m.mic_gain_db, -40.0, 24.0, 0.0);
        m.mic_eq.iter_mut().for_each(|v| fix(v, -24.0, 12.0, 0.0));
        fix(&mut m.mic_reverb, 0.0, 1.0, 0.0);
        fix(&mut m.mic_gate_db, -90.0, 0.0, -50.0);
        m.outputs.truncate(8);
        m.inputs.truncate(2);
        self.controllers.input.double_ms = self.controllers.input.double_ms.min(100);
        self.mk2 = self.mk2.sanitized();
        self.profiles.truncate(32);
        let l = &mut self.library;
        l.workers = l.workers.clamp(1, 16);
        l.backups = l.backups.clamp(1, 100);
        l.sessions = l.sessions.clamp(10, 100_000);
        l.watch.truncate(64);
        let (lo, hi) = (l.tempo.min_bpm, l.tempo.max_bpm);
        if !(lo.is_finite() && hi.is_finite() && lo >= 40.0 && hi <= 300.0 && hi >= lo * 2.0) {
            l.tempo = TempoOptions { flexible: l.tempo.flexible, ..Default::default() };
        }
        let s = &mut self.stems;
        s.threads = s.threads.clamp(1, 32);
        s.cache_mb = s.cache_mb.clamp(256, 1 << 20);
        if opendeck_stems::catalog::find(&s.model).is_none() {
            // Modèle retiré, ou réglages d'avant l'IA obligatoire : tout ce qui en dépendait repart du choix conseillé.
            let new = StemPrefs::default();
            (s.model, s.runtime) = (new.model, new.runtime);
        }
        let a = &mut self.automix;
        if ![4.0, 8.0, 16.0, 32.0, 64.0, 128.0].contains(&a.beats) {
            a.beats = 32.0;
        }
        let w = &mut a.weights;
        for v in [&mut w.key, &mut w.bpm, &mut w.energy, &mut w.genre, &mut w.mood, &mut w.vocal] {
            fix(v, 0.0, 1.0, 0.5);
        }
        let b = &mut self.broadcast;
        [&mut b.host, &mut b.mount, &mut b.user, &mut b.name, &mut b.genre].into_iter().for_each(|s| line(s, 200));
        if !b.mount.starts_with('/') {
            b.mount.insert(0, '/');
        }
        let c = &mut self.cloud;
        [&mut c.url, &mut c.user, &mut c.bucket, &mut c.region, &mut c.prefix].into_iter().for_each(|s| line(s, 500));
        c.keep = c.keep.clamp(1, 200);
        [&mut self.server.url, &mut self.server.user].into_iter().for_each(|s| line(s, 500));
        let x = &mut self.sources;
        [&mut x.dav_url, &mut x.dav_user].into_iter().for_each(|s| line(s, 500));
        // Un identifiant d'application n'a ni espace ni ponctuation : le reste est une erreur de copie.
        for s in [&mut x.spotify_client, &mut x.soundcloud_client] {
            s.retain(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            s.truncate(128);
        }
        x.deezer_profile = crate::sources::deezer_profile(&x.deezer_profile);
        x.cache_mb = x.cache_mb.clamp(512, 1 << 20);
        let x = &mut self.dmx;
        line(&mut x.target, 64);
        x.universe = x.universe.min(32_767);
        x.fixtures.retain(|f| (1..=510).contains(f));
        x.fixtures.truncate(170);
        fix(&mut x.brightness, 0.0, 1.0, 1.0);
        self.portal.minutes = self.portal.minutes.clamp(1, 240);
        self.portal.max_mb = self.portal.max_mb.clamp(10, 20_000);
        self.portal.remote_hours = self.portal.remote_hours.clamp(1, 24);
        if serde_json::to_string(&self.ui).map_or(usize::MAX, |s| s.len()) > 512 * 1024 {
            self.ui.clear();
        }
        self
    }

    /// Fusionne un correctif JSON partiel : les objets sont fusionnés, le reste est remplacé.
    pub fn patched(&self, patch: serde_json::Value) -> Result<Self, serde_json::Error> {
        fn merge(a: &mut serde_json::Value, b: serde_json::Value, depth: u8) {
            match (a, b) {
                (serde_json::Value::Object(a), serde_json::Value::Object(b)) if depth < 8 => {
                    b.into_iter().for_each(|(k, v)| merge(a.entry(k).or_insert(serde_json::Value::Null), v, depth + 1));
                }
                (a, b) => *a = b,
            }
        }
        let mut v = serde_json::to_value(self)?;
        merge(&mut v, patch, 0);
        Ok(serde_json::from_value::<Self>(v)?.sanitized())
    }
}
