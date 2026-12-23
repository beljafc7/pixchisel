import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
const local = args[0] === "--local";
if (local) args.shift();
if (process.platform !== "darwin" || args.length !== 1 || !args[0].endsWith(".app")) {
  console.error("Usage on macOS: npm run verify:macos -- [--local] /path/to/PixChisel.app");
  process.exit(1);
}

const app = path.resolve(args[0]);
const contents = path.join(app, "Contents");
const manifest = new URL("../src-tauri/tauri.conf.json", import.meta.url);
const config = JSON.parse(readFileSync(manifest, "utf8"));

try {
  // Verify the whole bundle. The linker can sign the executable alone on arm64.
  execFileSync("/usr/bin/codesign", ["--verify", "--deep", "--strict", "--verbose=2", app],
    { stdio: "inherit" });

  for (const [key, expected] of Object.entries({
    CFBundleIdentifier: config.identifier,
    CFBundleShortVersionString: config.version,
    CFBundleVersion: config.version,
  })) {
    const actual = execFileSync("/usr/libexec/PlistBuddy",
      ["-c", `Print :${key}`, path.join(contents, "Info.plist")], { encoding: "utf8" }).trim();
    if (actual !== expected) throw new Error(`${key} is ${actual}, expected ${expected}`);
  }

  for (const [source, destination] of Object.entries(config.bundle.resources)) {
    const bundled = readFileSync(path.join(contents, "Resources", destination));
    if (!bundled.equals(readFileSync(new URL(source, manifest)))) {
      throw new Error(`Resource mismatch: ${destination}`);
    }
  }

  if (local) {
    console.log("Local integrity verified. Gatekeeper and notarization checks skipped.");
  } else {
    execFileSync("/usr/sbin/spctl", ["--assess", "--type", "execute", "--verbose=4", app],
      { stdio: "inherit" });
    execFileSync("/usr/bin/xcrun", ["stapler", "validate", app], { stdio: "inherit" });
    console.log("Gatekeeper accepted the app and the stapled ticket is valid.");
  }
} catch (error) {
  console.error(`macOS verification failed: ${error.message}`);
  process.exitCode = 1;
}
