// Builds NOVA Bridge (tools/nova-minecraft-bridge) for every supported Minecraft version and
// copies the jars to src-tauri/resources/minecraft/, where NOVA embeds them (control/bridge.rs).
// Needs a JDK 21. Usage: node scripts/build-minecraft-bridge.mjs
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const project = join(root, "tools", "nova-minecraft-bridge");
const target = join(root, "src-tauri", "resources", "minecraft");
// The newest Minecraft of each Baritone release (tools/nova-minecraft-bridge/build.gradle).
const versions = ["1.20.1", "1.20.2", "1.20.4", "1.20.6", "1.21.1", "1.21.3", "1.21.4", "1.21.5", "1.21.8", "1.21.10", "1.21.11"];

// Java doesn't know antivirus HTTPS scanners' certificates; Windows' own list does.
const env = { ...process.env, GRADLE_OPTS: `${process.env.GRADLE_OPTS ?? ""} -Djavax.net.ssl.trustStoreType=Windows-ROOT`.trim() };
const gradlew = join(project, process.platform === "win32" ? "gradlew.bat" : "gradlew");

mkdirSync(target, { recursive: true });
// Jars of an older bridge version go.
for (const old of readdirSync(target)) {
  if (old.startsWith("nova-bridge-") && !old.startsWith("nova-bridge-1.1.0+")) rmSync(join(target, old));
}
for (const mc of versions) {
  console.log(`NOVA Bridge for Minecraft ${mc} …`);
  const result = spawnSync(`"${gradlew}"`, ["clean", "build", `-Pmc=${mc}`, "--no-daemon", "-q"], { cwd: project, env, stdio: "inherit", shell: process.platform === "win32" });
  if (result.status !== 0) {
    console.error(`Build for ${mc} failed`);
    process.exit(1);
  }
  const libs = join(project, "build", "libs");
  const jar = readdirSync(libs).find((name) => name === `nova-bridge-1.1.0+mc${mc}.jar`);
  if (!jar) {
    console.error(`No jar for ${mc} in ${libs}`);
    process.exit(1);
  }
  copyFileSync(join(libs, jar), join(target, jar));
  console.log(`  → src-tauri/resources/minecraft/${jar}`);
}
