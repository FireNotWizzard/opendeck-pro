export function makeMusic(dir: string, count?: number, bars?: number): { path: string; title: string; artist: string; bpm: number }[];
export function writeWav(path: string, audio: { L: Float32Array; R: Float32Array }, tags: Record<string, string>): void;
export function render(o: { bpm: number; root: number; bars?: number; seed?: number; minor?: boolean }): { L: Float32Array; R: Float32Array; seconds: number };
