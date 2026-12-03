import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { readFile, stat, writeFile } from "node:fs/promises";
import { basename, dirname, join, resolve } from "node:path";

const config = JSON.parse(await readFile("src-tauri/tauri.conf.json", "utf8"));
const pkg = JSON.parse(await readFile("package.json", "utf8"));
const version = config.version;
const name = `AudioForge_${version}_x64-setup.exe`;
const installer = resolve(process.argv[2] ?? "");
if (pkg.version !== version || !/^\d+\.\d+\.\d+$/.test(version) || basename(installer) !== name)
  throw new Error(`Indiquez le fichier Windows attendu pour cette version, ${name}.`);
const file = await stat(installer);
if (!file.isFile() || file.size === 0 || file.size > 32 * 1024 * 1024)
  throw new Error("Taille de l’installateur incompatible avec la mise à jour.");

function run(args, options = {}) {
  const result = spawnSync(process.execPath, args, { stdio: "inherit", ...options });
  if (result.error || result.status !== 0) throw new Error("La préparation de la mise à jour a échoué.");
}

run(["scripts/verify-code-signature.mjs", installer]);
const keyDir = join(process.env.LOCALAPPDATA, "AudioForge-Release-Signing");
const key = join(keyDir, "updater.key");
const publicKey = (await readFile(key + ".pub", "utf8")).trim();
if (publicKey !== config.plugins.updater.pubkey)
  throw new Error("La clé publique locale diffère de celle intégrée à AudioForge.");
const password = (await readFile(join(keyDir, "updater.password"), "utf8")).trim();
const signingEnvironment = { ...process.env };
delete signingEnvironment.TAURI_SIGNING_PRIVATE_KEY;
signingEnvironment.TAURI_SIGNING_PRIVATE_KEY_PATH = key;
signingEnvironment.TAURI_SIGNING_PRIVATE_KEY_PASSWORD = password;
run([
  "node_modules/@tauri-apps/cli/tauri.js", "signer", "sign",
  "--app-version", version, installer,
], {
  env: signingEnvironment,
  stdio: "ignore",
});
const signature = (await readFile(installer + ".sig", "utf8")).trim();
const hash = createHash("sha256");
for await (const chunk of createReadStream(installer)) hash.update(chunk);
const manifest = {
  version,
  sha256: hash.digest("hex"),
  platforms: {
    "windows-x86_64": {
      signature,
      url: `https://github.com/raphaelmounirpro-creator/Audio-Forge/releases/download/v${version}/${name}`,
    },
  },
};
const manifestPath = join(dirname(installer), "latest.json");
await writeFile(manifestPath, JSON.stringify(manifest, null, 2) + "\n");
console.log(`Mise à jour ${version} préparée dans ${manifestPath}.`);
