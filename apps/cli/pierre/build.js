import { build } from "esbuild";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const root = dirname(fileURLToPath(import.meta.url));
const result = await build({
  absWorkingDir: root,
  entryPoints: ["viewer.js"],
  bundle: true,
  minify: true,
  format: "esm",
  legalComments: "inline",
  loader: { ".wasm": "binary" },
  outfile: "viewer.mjs",
  write: false,
  metafile: true,
});
const output = result.metafile.outputs["viewer.mjs"];
if (output.imports.length) throw new Error("The viewer must contain its runtime dependencies");
const asset = resolve(root, "../assets/pierre-diffs-1.7.2");
writeFileSync(asset + ".mjs.gz", gzipSync(result.outputFiles[0].contents, { level: 9 }));
const packages = new Set();
for (const [input, contribution] of Object.entries(output.inputs)) {
  if (!input.includes("node_modules/") || !contribution.bytesInOutput) continue;
  const parts = input.split("/node_modules/").at(-1).replace(/^node_modules\//, "").split("/");
  const name = parts[0].startsWith("@") ? parts.slice(0, 2).join("/") : parts[0];
  packages.add(input.slice(0, input.lastIndexOf("node_modules/") + 13) + name);
}
const notices = [];
for (const directory of [...packages].sort()) {
  const path = resolve(root, directory);
  const pkg = JSON.parse(readFileSync(join(path, "package.json")));
  const files = readdirSync(path).filter(name => /^(licen[cs]e|notice|copying)(\.|$)/i.test(name)).sort();
  if (!files.length) throw new Error("Missing license text for " + directory);
  const contents = files.map(name => readFileSync(join(path, name), "utf8").trim());
  notices.push([pkg.name + " " + pkg.version, ...contents].join("\n\n"));
}
writeFileSync(asset + ".LICENSE", notices.join("\n\n") + "\n");
