export interface Image {
  width: number;
  height: number;
  data: Uint8Array;
}
export function decodePng(buf: Buffer): Image;
export function decodeIco(buf: Buffer): (Image & { size: number })[];
export function decodeIcns(buf: Buffer): (Image & { type: string })[];
export function measure(img: Image): { corners: number[]; across: number; down: number };
