// Renders public/logo.svg to PNGs and packs one .ico with every size Windows uses.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, copyFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const sizes = [16, 24, 32, 48, 64, 128, 256];
const work = mkdtempSync(join(tmpdir(), "darzi-icons-"));
const tauri = "node_modules/@tauri-apps/cli/tauri.js";
execFileSync(process.execPath, [tauri, "icon", "public/logo.svg", "-o", work, "-p", [...sizes, 512].join(",")]);
const png = (size) => join(work, `${size}x${size}.png`);

const images = sizes.map((size) => ({ size, data: readFileSync(png(size)) }));
const head = Buffer.alloc(6 + 16 * images.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(images.length, 4);
let offset = head.length;
images.forEach(({ size, data }, i) => {
  const at = 6 + i * 16;
  head.writeUInt8(size % 256, at);
  head.writeUInt8(size % 256, at + 1);
  head.writeUInt16LE(1, at + 4);
  head.writeUInt16LE(32, at + 6);
  head.writeUInt32LE(data.length, at + 8);
  head.writeUInt32LE(offset, at + 12);
  offset += data.length;
});
writeFileSync("src-tauri/icons/icon.ico", Buffer.concat([head, ...images.map((i) => i.data)]));
copyFileSync(png(32), "src-tauri/icons/32x32.png");
copyFileSync(png(128), "src-tauri/icons/128x128.png");
copyFileSync(png(512), "src-tauri/icons/icon.png");
rmSync(work, { recursive: true, force: true });
