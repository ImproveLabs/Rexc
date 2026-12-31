/** Builds the APKs of `device-tests-fixture`. Needs an Android SDK with platform 36 in ANDROID_HOME. */
import { fileURLToPath } from "node:url";

export const fixture = fileURLToPath(new URL("device-tests-fixture", import.meta.url));
export const buildTimeout = 600_000;
export const board = `${fixture}/build/rexc-testing/device.json`;
export const store = `${fixture}/library/build/rexc-testing/device.json`;

export async function gradle(...args: string[]) {
  const build = Bun.spawn([fileURLToPath(new URL("../../../gradlew", import.meta.url)), "--console=plain", ...args], {
    cwd: fixture,
    stdout: "pipe",
    stderr: "pipe",
  });
  const [out, errors, code] = await Promise.all([
    new Response(build.stdout).text(),
    new Response(build.stderr).text(),
    build.exited,
  ]);
  return { code, output: out + errors };
}

export async function build(...args: string[]) {
  const { code, output } = await gradle(...args);
  if (code !== 0) throw new Error(output);
  return output;
}
