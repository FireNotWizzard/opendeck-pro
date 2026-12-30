// Miroir des types Rust (`crates/*/src`). Toute évolution côté cœur se répercute ici.

export type CrossSide = 'a' | 'thru' | 'b';
export type SyncMode = 'off' | 'simple' | 'smart';
export type ColorMode = 'filter' | 'noise' | 'crush' | 'space' | 'dubEcho';
export type StemFx = 'off' | 'vocalEcho' | 'instrumentalEcho' | 'instrumentalBraker' | 'drumsEcho';
/** Écoute comparée : `original` rejoue le fichier, `sum` la somme des stems. */
export type StemListen = 'auto' | 'original' | 'sum';
export type DvsMode = 'internal' | 'relative' | 'absolute';
export type BusId =
  | { kind: 'deck'; index: number }
  | { kind: 'stem'; index: number }
  | { kind: 'master' }
  | { kind: 'mic' }
  | { kind: 'sampler' };
export type OutSource = { kind: 'none' | 'master' | 'booth' | 'phones' } | { kind: 'deck'; index: number };
export type InSource = { kind: 'none' | 'mic' } | { kind: 'dvs'; index: number };

export type DeckCmd =
  | { t: 'play' | 'pause' | 'togglePlay' | 'cueDown' | 'cueUp' | 'scratchBegin' | 'scratchEnd' | 'setLeader' }
  | { t: 'loopIn' | 'loopOut' | 'loopToggle' | 'loopExit' | 'rollEnd' | 'slicerRelease' | 'censorBegin' | 'censorEnd' }
  | { t: 'flipClear' }
  | { t: 'setCuePoint' | 'seek' | 'seekBy' | 'scratchMove'; sec: number }
  | { t: 'setTempo' | 'bend'; value: number }
  | { t: 'adjustTempo'; delta: number; range: number }
  | { t: 'nudge' | 'setQuantizeStep' | 'autoLoop' | 'loopMove' | 'rollBegin' | 'beatJump'; beats: number }
  | { t: 'setKeylock' | 'setQuantize' | 'setSlip' | 'setReverse' | 'cue' | 'flipRecord'; on: boolean }
  | { t: 'setKeyShift'; semitones: number }
  | { t: 'setSync'; mode: SyncMode }
  | { t: 'hotcueSet' | 'hotcueClear' | 'hotcuePress' | 'hotcueRelease' | 'slicerPress'; index: number }
  | { t: 'hotcueAssign'; index: number; sec: number; loopSec?: number }
  | { t: 'pitchPlay'; index: number; semitones: number }
  | { t: 'cueLoop'; index: number; beats: number }
  | { t: 'spin'; back: boolean; beats: number }
  | { t: 'loopScale'; factor: number }
  | { t: 'loopSet'; startSec: number; endSec: number; active: boolean }
  | { t: 'setSlicer'; domainBeats: number; sliceBeats: number }
  | { t: 'trim'; db: number }
  | { t: 'eq'; band: number; gain: number }
  | { t: 'eqKill'; band: number; on: boolean }
  | { t: 'color' | 'fader'; value: number }
  | { t: 'setColorMode'; mode: ColorMode }
  | { t: 'assign'; side: CrossSide }
  | { t: 'stemGain'; stem: number; gain: number }
  | { t: 'stemMute' | 'stemSolo'; stem: number; on: boolean }
  | { t: 'stemEq'; stem: number; band: number; gain: number }
  | { t: 'setStemFx'; fx: StemFx }
  | { t: 'setStemListen'; mode: StemListen }
  | { t: 'stemFxMask'; mask: number }
  | { t: 'flipPlay'; on: boolean; looped: boolean }
  | { t: 'setDvs'; mode: DvsMode };

export type MixerCmd =
  | { t: 'crossfader' | 'crossfaderCurve' | 'phonesMix' | 'micReverb'; value: number }
  | { t: 'crossfaderReverse' | 'splitCue' | 'micOn' | 'samplerCue'; on: boolean }
  | { t: 'masterGain' | 'boothGain' | 'phonesGain' | 'micGain' | 'samplerGain'; db: number }
  | { t: 'micEq'; band: number; db: number }
  | { t: 'talkover'; on: boolean; depthDb: number }
  | { t: 'internalBpm'; bpm: number }
  | { t: 'metronome'; out: 'off' | 'phones' | 'master' }
  | { t: 'resetLoudness' };

export interface FxSetup {
  kind: string;
  params: [number, number, number];
  wet: number;
  beats: number;
}
export type FxCmd =
  | { t: 'load'; bus: BusId; slot: number; setup: FxSetup }
  | { t: 'enable'; bus: BusId; slot: number; on: boolean }
  | { t: 'wet' | 'beats'; bus: BusId; slot: number; value: number }
  | { t: 'param'; bus: BusId; slot: number; index: number; value: number }
  | { t: 'pad'; deck: number; index: number; on: boolean }
  | { t: 'padSetup'; index: number; setup: FxSetup };

export type SampleMode = 'oneShot' | 'gate' | 'loop';
export type SamplerCmd =
  | { t: 'press' | 'release' | 'stop'; slot: number }
  | { t: 'stopAll' }
  | { t: 'bank'; index: number }
  | { t: 'mode'; slot: number; mode: SampleMode }
  | { t: 'sync'; slot: number; on: boolean }
  | { t: 'gain' | 'pan' | 'filter'; slot: number; value: number }
  | { t: 'quantize'; beats: number };

export type PatternCmd =
  | { t: 'run'; on: boolean }
  | { t: 'step'; pattern: number; track: number; step: number; velocity: number }
  | { t: 'select' | 'clear'; pattern: number }
  | { t: 'gain'; db: number }
  | { t: 'swing'; value: number }
  | { t: 'trackGain'; track: number; value: number };

export type ArpMode = 'off' | 'up' | 'down' | 'upDown' | 'random';
export type JamCmd =
  | { t: 'noteOn'; note: number; velocity: number }
  | { t: 'noteOff'; note: number }
  | { t: 'allOff' }
  | { t: 'patch'; index: number }
  | { t: 'arp'; mode: ArpMode; beats: number }
  | { t: 'gain'; db: number }
  | { t: 'cutoff' | 'release' | 'echo'; value: number };

export type EngineCmd =
  | { target: 'deck'; deck: number; cmd: DeckCmd }
  | { target: 'mixer'; cmd: MixerCmd }
  | { target: 'fx'; cmd: FxCmd }
  | { target: 'sampler'; cmd: SamplerCmd }
  | { target: 'pattern'; cmd: PatternCmd }
  | { target: 'jam'; cmd: JamCmd };

export interface DeckState {
  loadId: number;
  playing: boolean;
  scratching: boolean;
  position: number;
  slipPosition: number | null;
  duration: number;
  rate: number;
  tempo: number;
  bpm: number;
  beat: number;
  sync: number;
  /** Écart avec le deck meneur, en temps (-0,5 à 0,5) ; `null` sans référence. */
  phase: number | null;
  leader: boolean;
  keylock: boolean;
  keyShift: number;
  quantize: boolean;
  slip: boolean;
  reverse: boolean;
  loopActive: boolean;
  loopIn: number | null;
  loopOut: number | null;
  cuePoint: number;
  hotcues: ({ sec: number; loopSec: number } | null)[];
  peak: [number, number];
  rms: number;
  pfl: boolean;
  fader: number;
  trimDb: number;
  autoGainDb: number;
  eq: [number, number, number];
  eqKill: number;
  color: number;
  colorMode: number;
  assign: number;
  stemGains: number[];
  stemMutes: number;
  stemSolos: number;
  stemFx: number;
  /** 0 : automatique, 1 : morceau d'origine, 2 : somme des stems. */
  stemListen: number;
  stemsLoaded: boolean;
  buffering: boolean;
  flipRecording: boolean;
  flipPlaying: boolean;
  flipLen: number;
  dvsMode: number;
  dvsQuality: number;
  dvsSpeed: number;
  slicerSlice: number;
  stretching: boolean;
  /** Pads d'effet tenus, un bit chacun. */
  padFx: number;
}

/** Guide de calage d'un deck, calculé par le cœur. */
export interface DeckGuide {
  /** 1 = ralentir, -1 = accélérer. */
  tempo: number;
  /** 1 = en retard, pousser ; -1 = en avance, retenir. */
  beat: number;
  bpmDiff: number | null;
  offset: number | null;
  /** 1 = moins de 30 s, 2 = moins de 15 s. */
  ending: number;
}

export interface EngineState {
  sampleRate: number;
  decks: DeckState[];
  clockBpm: number;
  clockBeat: number;
  crossfader: number;
  masterPeak: [number, number];
  masterRms: number;
  phonesPeak: number;
  micPeak: number;
  micOn: boolean;
  lufsM: number;
  lufsS: number;
  lufsI: number;
  limiterDb: number;
  masterDb: number;
  boothDb: number;
  phonesDb: number;
  phonesMix: number;
  splitCue: boolean;
  talkover: boolean;
  samplerPlaying: number;
  samplerBank: number;
  samplerPos: number[];
  patternRunning: boolean;
  patternStep: number;
  patternIndex: number;
  callbacks: number;
  frames: number;
  xruns: number;
  overruns: number;
  dspLoad: number;
  dspPeak: number;
  bufferFrames: number;
  droppedCmds: number;
  /** Attente du dernier pad avant son calcul, et la pire, en millisecondes. */
  triggerMs: number;
  triggerPeakMs: number;
  guide: DeckGuide[];
  previewSec: number | null;
  /** 0 = éteint, 1 = casque, 2 = salle. */
  metronome: number;
  cpu: number;
  ramMb: number;
  /** Messages de contrôleurs, pendant la dernière seconde puis depuis le démarrage. */
  midiRate: number;
  midiTotal: number;
}

export interface Track {
  id: number;
  path: string;
  title: string;
  artist: string;
  album: string;
  genre: string;
  year: number | null;
  comment: string;
  label: string;
  remixer: string;
  duration: number;
  sampleRate: number;
  bitrate: number;
  codec: string;
  size: number;
  source: string;
  addedAt: number;
  rating: number;
  color: string;
  bpm: number | null;
  bpmLocked: boolean;
  key: number | null;
  camelot: string | null;
  energy: number | null;
  danceability: number | null;
  vocal: number | null;
  mood: number | null;
  lufs: number | null;
  autoGain: number;
  playCount: number;
  lastPlayed: number | null;
  missing: boolean;
  analyzed: boolean;
  cueSec: number;
  tags: string[];
}

export interface Anchor {
  pos: number;
  beat: number;
  bpm: number;
}
export type SectionKind = 'intro' | 'verse' | 'build' | 'drop' | 'break' | 'outro';
export interface Section {
  start: number;
  end: number;
  bars: number;
  kind: SectionKind;
  energy: number;
}
export type CueKind = 'hot' | 'loop' | 'memory';
export interface Cue {
  kind: CueKind;
  idx: number;
  sec: number;
  loopSec: number;
  name: string;
  color: string;
}

export interface DeckStems {
  /** `missing` : aucun modèle à utiliser, rien n'a été calculé. */
  state: '' | 'none' | 'missing' | 'working' | 'ready' | 'failed';
  progress: number;
  model: string;
  /** Faux pour les filtres, jamais présentés comme de l'IA. */
  ai: boolean;
  /** Stems présents (bit i = stem i). */
  parts: number;
  backend: string;
  cached: boolean;
  message: string | null;
}
export interface StemsInfo {
  models: {
    id: string;
    name: string;
    /** Français, puis anglais. */
    description: [string, string];
    license: string;
    source: string;
    size: number;
    installed: boolean;
    ai: boolean;
    stems: number;
    precision: 'FP32' | 'FP16' | 'INT8';
    recommended: boolean;
    /** Vitesse mesurée sur cet ordinateur : 2 = deux fois plus vite que la lecture. */
    speed: number | null;
    backend: string | null;
  }[];
  runtimes: { id: string; name: string; size: number; installed: boolean }[];
  bestRuntime: string | null;
  engine: { state: 'ready' | 'noModel' | 'noRuntime'; model: string; name: string; stems: number; ai: boolean; backend: string | null };
  cacheBytes: number;
}

export interface DeckInfo {
  loadId: number;
  track: Track | null;
  decoding: boolean;
  anchors: Anchor[];
  sections: Section[];
  cues: Cue[];
  /** Passages chantés, en secondes. */
  vocals: [number, number][];
  stems: DeckStems;
  flips: { id: number; name: string; jumps: number }[];
  flipReady: boolean;
  hasVideo: boolean;
  hasLyrics: boolean;
}

export interface SlotPrefs {
  mode: SampleMode;
  sync: boolean;
  gain: number;
  pan: number;
  filter: number;
}
export interface JamPrefs {
  patch: number;
  arp: ArpMode;
  beats: number;
  db: number;
  cutoff: number;
  release: number;
  echo: number;
}
export interface Mirror {
  fx: { setup: FxSetup; on: boolean }[][];
  padFx: FxSetup[];
  slots: SlotPrefs[][];
  bank: number;
  quantize: number;
  samplerDb: number;
  samplerCue: boolean;
  patterns: number[][][];
  pattern: number;
  trackGains: number[];
  patternDb: number;
  swing: number;
  crossfaderReverse: boolean;
  internalBpm: number;
  jam: JamPrefs;
  stemFxMask: number[];
}

export interface SampleMeta {
  name: string;
  bpm: number;
  seconds: number;
  color: string;
}

export interface QueueItem {
  uid: number;
  trackId: number;
  title: string;
  artist: string;
  bpm: number | null;
  camelot: string | null;
  duration: number;
}

export interface Job {
  id: number;
  kind: string;
  label: string;
  progress: number;
  state: 'running' | 'done' | 'failed' | 'cancelled';
  message: string | null;
  result: unknown;
}

export interface DeviceConfig {
  output: string | null;
  phones: string | null;
  input: string | null;
  sampleRate: number | null;
  bufferFrames: number | null;
}
export interface DeviceInfo {
  host: string;
  id: string;
  name: string;
  /** Faux pour une carte ASIO jamais ouverte : ses voies ne sont pas encore connues. */
  known: boolean;
  outputs: number;
  inputs: number;
  defaultOutput: boolean;
  defaultInput: boolean;
  sampleRates: number[];
}
export interface AudioStatus {
  mode: string;
  output: string;
  outputChannels: number;
  deviceRate: number;
  engineRate: number;
  bufferFrames: number;
  latencyMs: number;
  phones: string | null;
  input: string | null;
  message: string | null;
}

export type ButtonMode = 'fx' | 'cue' | 'loop' | 'kill';
export interface Mk2Config {
  jogTicks: number;
  jogSensitivity: number;
  jogInertia: number;
  jogDebounceMs: number;
  scratchReleaseMs: number;
  pitchTicks: number;
  crossfaderReverse: boolean;
  beatJump: number;
  autoLoop: number;
  longPressMs: number;
}
/** Commande physique : message MIDI, ou champ du rapport d'un contrôleur USB sans MIDI. */
export type ControlSource =
  | { type: 'note' | 'cc' | 'cc14'; channel: number; number: number }
  | { type: 'pitchBend'; channel: number }
  | { type: 'hid'; report: number; bit: number; size: number; max: number };
export type Takeover = 'jump' | 'cross' | 'relative';
export type CurveKind = 'linear' | 'slow' | 'fast' | 'sCurve';
export type ControlKind = { type: string; [k: string]: unknown };
export interface Binding {
  source: ControlSource;
  kind: ControlKind;
  action: string;
  deck?: number;
  index?: number;
  slot?: number;
  band?: number;
  stem?: number;
  beats?: number;
  shift?: boolean;
}
export interface Profile {
  name: string;
  ports: string[];
  /** Contrôleur USB sans MIDI, `fabricant:produit`. */
  usb?: string;
  shift: ControlSource | null;
  bindings: Binding[];
  leds: ({ action: string; target: ControlSource; on?: number; off?: number } & Partial<Binding>)[];
  script: string | null;
  /** Canal utilisé quand Shift est tenu, pads annoncés deux fois, messages de départ : repris tels quels. */
  layers?: unknown[];
  samePad?: unknown[];
  init?: number[][];
}
/** Une image du moniteur MIDI. */
export interface MonitorFrame {
  lines: { device: string; bytes: number[] }[];
  hidden: number;
  rate: number;
  received: number;
  queue: number;
  controls: ({ device: string; source: ControlSource; raw: number; dsp: number | null; waiting: boolean } & Omit<Binding, 'source' | 'kind'>)[];
}
export interface HwDevice {
  name: string;
  transport: string;
  connected: boolean;
  profile: string | null;
  problem: string | null;
  /** À configurer, profil de l'utilisateur, profil fourni, ou pilote dédié. */
  support: 'none' | 'user' | 'builtin' | 'driver';
  usb: string | null;
}

export type TransitionStyle = 'crossfade' | 'bassSwap' | 'filter' | 'stemBlend';
export type AudioFormat = 'wav' | 'flac' | 'ogg' | 'mp3';

export interface Settings {
  lang: 'fr' | 'en';
  audio: DeviceConfig;
  decks: {
    keylock: boolean;
    /** Calage général, en temps ; 0 = tout part à l'appui. */
    gridStep: number;
    autoGain: boolean;
    autoCue: boolean;
    lockPlaying: boolean;
    pitchRange: [number, number, number, number];
    assign: CrossSide[];
    colorMode: ColorMode;
    startTime: number;
    brakeTime: number;
  };
  mixer: {
    curve: number;
    masterDb: number;
    boothDb: number;
    phonesDb: number;
    phonesMix: number;
    ceilingDb: number;
    maximizerDb: number;
    talkoverDb: number;
    micGainDb: number;
    micEq: [number, number, number];
    micReverb: number;
    micGateDb: number;
    outputs: OutSource[];
    inputs: InSource[];
  };
  controllers: { takeover: Takeover; doubleMs: number; guide: boolean };
  mk2: Mk2Config;
  profiles: Profile[];
  library: {
    watch: string[];
    template: string;
    organizeRoot: string | null;
    organizeNew: boolean;
    analyzeNew: boolean;
    analyzeIdle: boolean;
    workers: number;
    tempo: { minBpm: number; maxBpm: number; flexible: boolean };
    backups: number;
    sessions: number;
    lyricsOnline: boolean;
  };
  stems: {
    model: string;
    provider: 'auto' | 'cpu' | 'cuda' | 'directml' | 'coreml';
    quality: 'auto' | 'fast' | 'max';
    threads: number;
    auto: boolean;
    cacheMb: number;
    runtime: string;
    library: string | null;
    mirror: string | null;
  };
  automix: {
    style: TransitionStyle;
    beats: number;
    endless: boolean;
    repeat: boolean;
    restoreTempo: boolean;
    weights: Weights;
  };
  record: { dir: string | null; format: AudioFormat; split: boolean };
  broadcast: {
    protocol: 'icecast' | 'shoutcast';
    host: string;
    port: number;
    tls: boolean;
    mount: string;
    user: string;
    name: string;
    genre: string;
    mp3: boolean;
    public: boolean;
  };
  cloud: {
    kind: 'off' | 'folder' | 'webdav' | 's3';
    folder: string | null;
    url: string;
    user: string;
    bucket: string;
    region: string;
    prefix: string;
    encrypt: boolean;
    keep: number;
  };
  portal: { minutes: number; maxMb: number; remoteHours: number };
  server: { kind: 'off' | 'subsonic' | 'jellyfin'; url: string; user: string };
  sources: { spotifyClient: string; soundcloudClient: string; deezer: boolean; deezerProfile: string; davUrl: string; davUser: string; cacheMb: number };
  dmx: {
    enabled: boolean;
    target: string;
    universe: number;
    mode: 'beatChase' | 'energy' | 'pulse';
    color: [number, number, number];
    fixtures: number[];
    brightness: number;
  };
  ui: Record<string, unknown>;
}

export interface Weights {
  key: number;
  bpm: number;
  energy: number;
  genre: number;
  mood: number;
  vocal: number;
}

export interface AppState {
  version: string;
  revision: number;
  decks: DeckInfo[];
  mirror: Mirror;
  sampler: (SampleMeta | null)[][];
  automix: { on: boolean; queue: QueueItem[]; phase: 'idle' | 'playing' | 'mixing'; deck: number; next: number | null };
  analysis: { pending: number; running: number; paused: boolean };
  audio: AudioStatus | null;
  hardware: {
    devices: HwDevice[];
    mk2: [ButtonMode, boolean, number][] | null;
    simulator: 'hid' | 'midi' | null;
    learning: boolean;
    monitor: boolean;
  };
  recording: { name: string; format: AudioFormat; split: boolean; seconds: number } | null;
  broadcast: { state: string; message: string | null; seconds: number; bytes: number; title: string } | null;
  timeline: { playing: boolean; track: number | string | null };
  portal: { url: string; qr: string; received: number; secondsLeft: number; remote: boolean; connected: boolean } | null;
  session: number;
  /** Début du set, en secondes Unix ; 0 tant que rien n'a joué. */
  sessionAt: number;
  jobs: Job[];
  settings: Settings;
}

export type SmartField =
  | 'title' | 'artist' | 'album' | 'genre' | 'comment' | 'label' | 'remixer' | 'path' | 'source' | 'color' | 'codec' | 'tag' | 'key'
  | 'bpm' | 'energy' | 'danceability' | 'vocal' | 'mood' | 'year' | 'rating' | 'playCount' | 'duration' | 'bitrate' | 'addedDays'
  | 'playedDays' | 'analyzed' | 'missing';
export type SmartOp =
  | 'is' | 'isNot' | 'contains' | 'notContains' | 'startsWith' | 'gt' | 'gte' | 'lt' | 'lte' | 'between' | 'isEmpty' | 'isNotEmpty'
  | 'compatible';
export type Rule =
  | { type: 'group'; join: 'and' | 'or' | 'not'; rules: Rule[] }
  | { type: 'cond'; field: SmartField; op: SmartOp; value?: string | number | boolean | null; value2?: string | number | null };

export interface Crate {
  id: number;
  parentId: number | null;
  name: string;
  position: number;
  color: string;
  rules: Rule | null;
  count: number;
}

export type SortKey =
  | 'artist' | 'title' | 'album' | 'genre' | 'bpm' | 'key' | 'energy' | 'year' | 'rating' | 'duration' | 'addedAt' | 'playCount'
  | 'lastPlayed' | 'danceability' | 'vocal' | 'mood' | 'position';
export interface Query {
  text?: string;
  crateId?: number | null;
  recursive?: boolean;
  rule?: Rule | null;
  sort?: SortKey;
  desc?: boolean;
  offset?: number;
  limit?: number;
}
export interface Page {
  total: number;
  totalSecs: number;
  tracks: Track[];
}

export interface FxPreset {
  id: string;
  name: string;
  category: string;
  setup: FxSetup;
  params: [string, string, string];
}
export interface Mk2Control {
  id: string;
  type: 'button' | 'absolute' | 'relative';
  hid: { byte: number; mask?: number | null };
  midi: number | null;
  led?: unknown;
  label: string;
}
export interface Catalog {
  fx: FxPreset[];
  drums: string[];
  synths: string[];
  pattern: { tracks: number; steps: number; count: number };
  mk2: { name: string; hid: { reportId: number; length: number }; midi: { status: number }; controls: Mk2Control[] };
  controllers: { maker: string; name: string }[];
  ffmpeg: boolean;
  hardware: boolean;
  paths: { recordings: string; music: string };
}

export interface Parts {
  key: number;
  bpm: number;
  energy: number;
  genre: number;
  mood: number;
  vocal: number;
}
export interface LyricLine {
  /** Seconde ; absente quand les paroles ne sont pas synchronisées. */
  t: number | null;
  text: string;
}
export interface Lyrics {
  source: '' | 'file' | 'tags' | 'online';
  synced: boolean;
  lines: LyricLine[];
}
export interface FolderEntry {
  name: string;
  path: string;
  /** Morceau déjà dans la bibliothèque. */
  track: number | null;
  size: number;
}
export interface FolderView {
  path: string | null;
  parent: string | null;
  dirs: FolderEntry[];
  files: FolderEntry[];
  cut: boolean;
}
export interface Suggestion {
  track: Track;
  score: number;
  parts: Parts;
  tempoShift: number;
  /** Fois où vous l'avez déjà joué juste après. */
  followed: number;
}

export type Software = 'rekordbox' | 'serato' | 'traktor' | 'virtualdj' | 'mixxx' | 'enginedj';
export interface Found {
  software: Software;
  /** Absent quand la collection doit d'abord être exportée par son logiciel. */
  path: string | null;
}
export interface Health {
  tracks: number;
  missing: number;
  unanalyzed: number;
  noArtist: number;
  noGenre: number;
  noYear: number;
  noKey: number;
  lowQuality: number;
  fixes: number;
}
export interface TagFix {
  track: number;
  field: 'title' | 'artist' | 'album' | 'genre';
  from: string;
  to: string;
  reason: 'encoding' | 'spacing' | 'junk' | 'artistInTitle' | 'trackNumber' | 'genreSpelling' | 'capitals';
  sure: boolean;
}
export interface TagBatch {
  id: number;
  createdAt: number;
  count: number;
  undone: boolean;
}
export interface Album {
  album: string;
  artist: string;
  year: number | null;
  tracks: number;
  cover: number;
  secs: number;
  addedAt: number;
}
export type SourceId = 'server' | 'webdav' | 'spotify' | 'deezer' | 'soundcloud';
/** `full` : fichiers entiers, sur les decks. Les autres ne donnent que leurs listes. */
export type Capability = 'full' | 'lists' | 'listsAndClips';
export interface SourceInfo {
  id: SourceId;
  ready: boolean;
  capability: Capability;
  account: string | null;
  /** Adresse de retour à enregistrer chez le service, pour ceux à compte. */
  callback: string | null;
}
export interface RemoteTrack {
  id: string;
  title: string;
  artist: string;
  album: string;
  year: number | null;
  genre: string;
  duration: number;
  size: number | null;
  format: string;
  link: string;
  cover: string;
  clip: boolean;
  /** Fichier de la bibliothèque reconnu comme le même morceau. */
  local: number | null;
}
export interface RemoteList {
  id: string;
  kind: 'playlist' | 'album' | 'folder' | 'likes';
  title: string;
  artist: string;
  year: number | null;
  tracks: number | null;
  link: string;
  cover: string;
  synced: number | null;
}
export interface Listing {
  lists: RemoteList[];
  tracks: RemoteTrack[];
  next: string | null;
}
/** Titre de la liste d'achats. */
export interface Wish {
  id: number;
  title: string;
  artist: string;
  album: string;
  duration: number | null;
  source: string;
  link: string;
  addedAt: number;
  crates: number[];
}

export interface Point {
  t: number;
  v: number;
}
export interface Automation {
  volume: Point[];
  low: Point[];
  mid: Point[];
  high: Point[];
  filter: Point[];
  fxWet: Point[];
  stems: Point[][];
}
export interface Clip {
  id: string;
  trackId: number;
  title: string;
  artist: string;
  lane: number;
  start: number;
  sourceIn: number;
  sourceOut: number;
  rate: number;
  keyShift: number;
  gainDb: number;
  bpm: number;
  automation: Automation;
  fx: FxSetup | null;
}
export interface Project {
  name: string;
  clips: Clip[];
  masterDb: number;
}

export type AppEvent =
  | { type: 'engine'; state: EngineState }
  | { type: 'app'; state: AppState }
  | { type: 'toast'; level: 'info' | 'success' | 'warning' | 'error'; text: string }
  | { type: 'library' }
  | { type: 'ui'; action: 'browse' | 'pane' | 'load' | 'enter' | 'padMode' | 'suggest' | 'prepare'; deck: number | null; value: number }
  | { type: 'learned'; device: string; usb: string | null; source: ControlSource; kind: ControlKind }
  | { type: 'monitor'; frame: MonitorFrame }
  | { type: 'sim'; state: { values: Record<string, number>; leds: Record<string, boolean> } }
  | { type: 'job'; job: Job };
