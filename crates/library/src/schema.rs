//! Migrations versionnées (`PRAGMA user_version`). On n'édite jamais une migration publiée : on en ajoute une.

pub const MIGRATIONS: &[&str] = &[
    // 1 : schéma initial
    r#"
CREATE TABLE tracks (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL DEFAULT '',
  artist TEXT NOT NULL DEFAULT '',
  album TEXT NOT NULL DEFAULT '',
  genre TEXT NOT NULL DEFAULT '',
  year INTEGER,
  comment TEXT NOT NULL DEFAULT '',
  label TEXT NOT NULL DEFAULT '',
  remixer TEXT NOT NULL DEFAULT '',
  track_no INTEGER,
  duration REAL NOT NULL DEFAULT 0,
  sample_rate INTEGER NOT NULL DEFAULT 0,
  channels INTEGER NOT NULL DEFAULT 0,
  bitrate INTEGER NOT NULL DEFAULT 0,
  codec TEXT NOT NULL DEFAULT '',
  size INTEGER NOT NULL DEFAULT 0,
  mtime INTEGER NOT NULL DEFAULT 0,
  sha256 BLOB,
  source TEXT NOT NULL DEFAULT 'local',
  added_at INTEGER NOT NULL,
  rating INTEGER NOT NULL DEFAULT 0 CHECK (rating BETWEEN 0 AND 5),
  color TEXT NOT NULL DEFAULT '',
  bpm REAL,
  bpm_locked INTEGER NOT NULL DEFAULT 0,
  bpm_confidence REAL NOT NULL DEFAULT 0,
  key INTEGER CHECK (key BETWEEN 0 AND 23),
  key_locked INTEGER NOT NULL DEFAULT 0,
  key_confidence REAL NOT NULL DEFAULT 0,
  camelot INTEGER,
  energy INTEGER,
  danceability INTEGER,
  vocal INTEGER,
  mood INTEGER,
  lufs REAL,
  peak REAL,
  auto_gain REAL NOT NULL DEFAULT 0,
  play_count INTEGER NOT NULL DEFAULT 0,
  last_played INTEGER,
  missing INTEGER NOT NULL DEFAULT 0,
  analyzed INTEGER NOT NULL DEFAULT 0,
  cue_sec REAL NOT NULL DEFAULT 0
);
CREATE INDEX tracks_bpm ON tracks(bpm);
CREATE INDEX tracks_camelot ON tracks(camelot);
CREATE INDEX tracks_size ON tracks(size);
CREATE INDEX tracks_genre ON tracks(genre COLLATE NOCASE);

CREATE TABLE analysis (
  track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  json TEXT NOT NULL,
  waveform BLOB NOT NULL,
  overview BLOB NOT NULL,
  fingerprint BLOB NOT NULL
);
CREATE TABLE grids (
  track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  json TEXT NOT NULL,
  locked INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE cues (
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('hot','loop','memory')),
  idx INTEGER NOT NULL CHECK (idx BETWEEN 0 AND 63),
  sec REAL NOT NULL,
  loop_sec REAL NOT NULL DEFAULT 0,
  name TEXT NOT NULL DEFAULT '',
  color TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (track_id, kind, idx)
) WITHOUT ROWID;
CREATE TABLE flips (
  id INTEGER PRIMARY KEY,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  json TEXT NOT NULL
);
CREATE INDEX flips_track ON flips(track_id);

CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE);
CREATE TABLE track_tags (
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  PRIMARY KEY (track_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX track_tags_tag ON track_tags(tag_id);

CREATE TABLE crates (
  id INTEGER PRIMARY KEY,
  parent_id INTEGER REFERENCES crates(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  position INTEGER NOT NULL DEFAULT 0,
  rules TEXT,
  color TEXT NOT NULL DEFAULT ''
);
CREATE INDEX crates_parent ON crates(parent_id);
CREATE TABLE crate_tracks (
  crate_id INTEGER NOT NULL REFERENCES crates(id) ON DELETE CASCADE,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  PRIMARY KEY (crate_id, track_id)
) WITHOUT ROWID;
CREATE INDEX crate_tracks_track ON crate_tracks(track_id);

CREATE TABLE sessions (id INTEGER PRIMARY KEY, name TEXT NOT NULL, started_at INTEGER NOT NULL);
CREATE TABLE plays (
  id INTEGER PRIMARY KEY,
  session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  title TEXT NOT NULL,
  artist TEXT NOT NULL,
  deck INTEGER NOT NULL,
  played_at INTEGER NOT NULL
);
CREATE INDEX plays_session ON plays(session_id);

CREATE TABLE settings (key TEXT PRIMARY KEY, json TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE documents (
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (kind, name)
) WITHOUT ROWID;

CREATE TABLE organize_batches (id INTEGER PRIMARY KEY, root TEXT NOT NULL, created_at INTEGER NOT NULL, state TEXT NOT NULL);
CREATE TABLE organize_ops (
  batch_id INTEGER NOT NULL REFERENCES organize_batches(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  track_id INTEGER,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending','done','failed','undone')),
  PRIMARY KEY (batch_id, seq)
) WITHOUT ROWID;

CREATE VIRTUAL TABLE tracks_fts USING fts5(
  title, artist, album, genre, label, remixer, comment,
  content='tracks', content_rowid='id', tokenize='unicode61 remove_diacritics 2', prefix='2 3'
);
CREATE TRIGGER tracks_ai AFTER INSERT ON tracks BEGIN
  INSERT INTO tracks_fts(rowid,title,artist,album,genre,label,remixer,comment)
  VALUES (new.id,new.title,new.artist,new.album,new.genre,new.label,new.remixer,new.comment);
END;
CREATE TRIGGER tracks_ad AFTER DELETE ON tracks BEGIN
  INSERT INTO tracks_fts(tracks_fts,rowid,title,artist,album,genre,label,remixer,comment)
  VALUES ('delete',old.id,old.title,old.artist,old.album,old.genre,old.label,old.remixer,old.comment);
END;
CREATE TRIGGER tracks_au AFTER UPDATE OF title,artist,album,genre,label,remixer,comment ON tracks BEGIN
  INSERT INTO tracks_fts(tracks_fts,rowid,title,artist,album,genre,label,remixer,comment)
  VALUES ('delete',old.id,old.title,old.artist,old.album,old.genre,old.label,old.remixer,old.comment);
  INSERT INTO tracks_fts(rowid,title,artist,album,genre,label,remixer,comment)
  VALUES (new.id,new.title,new.artist,new.album,new.genre,new.label,new.remixer,new.comment);
END;
"#,
    // 2 : corrections d'étiquettes annulables
    r#"
CREATE TABLE tag_batches (id INTEGER PRIMARY KEY, created_at INTEGER NOT NULL, undone INTEGER NOT NULL DEFAULT 0);
CREATE TABLE tag_edits (
  batch_id INTEGER NOT NULL REFERENCES tag_batches(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  field TEXT NOT NULL CHECK (field IN ('title','artist','album','genre')),
  before TEXT NOT NULL,
  after TEXT NOT NULL,
  PRIMARY KEY (batch_id, seq)
) WITHOUT ROWID;
CREATE INDEX tag_edits_track ON tag_edits(track_id);
"#,
    // 3 : morceaux d'un serveur personnel, liste d'achats, listes suivies chez les services
    r#"
CREATE TABLE remote_tracks (
  track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  source TEXT NOT NULL,
  account TEXT NOT NULL,
  remote_id TEXT NOT NULL,
  UNIQUE (source, account, remote_id)
) WITHOUT ROWID;
CREATE TABLE wanted (
  id INTEGER PRIMARY KEY,
  match_key TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  artist TEXT NOT NULL DEFAULT '',
  album TEXT NOT NULL DEFAULT '',
  duration REAL,
  source TEXT NOT NULL DEFAULT '',
  link TEXT NOT NULL DEFAULT '',
  added_at INTEGER NOT NULL
);
CREATE TABLE wanted_crates (
  wanted_id INTEGER NOT NULL REFERENCES wanted(id) ON DELETE CASCADE,
  crate_id INTEGER NOT NULL REFERENCES crates(id) ON DELETE CASCADE,
  PRIMARY KEY (wanted_id, crate_id)
) WITHOUT ROWID;
CREATE INDEX wanted_crates_crate ON wanted_crates(crate_id);
CREATE TABLE source_lists (
  source TEXT NOT NULL,
  list_id TEXT NOT NULL,
  crate_id INTEGER NOT NULL REFERENCES crates(id) ON DELETE CASCADE,
  synced_at INTEGER NOT NULL,
  PRIMARY KEY (source, list_id)
) WITHOUT ROWID;
CREATE INDEX source_lists_crate ON source_lists(crate_id);
"#,
];
