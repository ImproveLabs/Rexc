// The two configs autolinking reads, each a `"rexc"` key in a file the package already has: a module's in its
// `expo-module.config.json`, beside Expo's own keys, and the app's in its package.json (docs/AUTOLINKING.md).
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";

/** The file holding a module's config, under {@link MODULE_CONFIG_KEY}. Expo ignores keys it does not know. */
export const MODULE_CONFIG_FILE = "expo-module.config.json";
export const MODULE_CONFIG_KEY = "rexc";

const androidLibrarySchema = z.strictObject({
  crate: z.string().min(1),
});

export const moduleConfigSchema = z.strictObject({
  crate: z.string().min(1).optional(),
  android: z
    .strictObject({
      project: z.string().min(1),
      libraries: z.array(androidLibrarySchema).optional(),
    })
    .optional(),
  apple: z.strictObject({ podspec: z.string().min(1) }).optional(),
});
export type ModuleConfig = z.infer<typeof moduleConfigSchema>;

/** The link crates a `link.crates` entry can join: `android` and `apple` (the app's library), `web`
 * (`rexc rust build --platform web`) and `node` (the Node add-on). */
export const LINK_PLATFORMS = ["android", "apple", "web", "node"] as const;
export type LinkPlatform = (typeof LINK_PLATFORMS)[number];
/** A `link.crates` entry: a crate directory, linked by every link crate, or one with the link crates it joins. */
const linkCrateSchema = z.union([
  z.string().min(1),
  z.strictObject({ path: z.string().min(1), platforms: z.array(z.enum(LINK_PLATFORMS)).min(1) }),
]);

export const appConfigSchema = z.strictObject({
  /** What Gradle and CocoaPods start Rexc with. They read it themselves, before they can start Rexc. */
  runtime: z.enum(["node", "bun"]).default("node"),
  autolinking: z
    .strictObject({
      exclude: z.array(z.string()).default([]),
      localModules: z.string().default("modules"),
    })
    .default({ exclude: [], localModules: "modules" }),
  link: z
    .strictObject({
      /** When set, this app crate is the shipped cdylib/staticlib; the generated link crate is an rlib. */
      owner: z.string().min(1).optional(),
      library: z.string().regex(/^[a-z_][a-z0-9_]*$/).default("rexc_app"),
      crates: z.array(linkCrateSchema).default([]),
      dir: z.string().default(".rexc/link"),
      entry: z.string().min(1).default("src/lib.rs"),
      autoStart: z.boolean().default(true),
    })
    .default({ library: "rexc_app", crates: [], dir: ".rexc/link", entry: "src/lib.rs", autoStart: true }),
});
export type AppConfig = z.infer<typeof appConfigSchema>;

export class ConfigError extends Error {
  override name = "ConfigError";
}

function parse<T>(schema: z.ZodType<T>, value: unknown, place: string): T {
  const result = schema.safeParse(value);
  if (!result.success) throw new ConfigError(`${place}: ${z.prettifyError(result.error)}`);
  return result.data;
}

export function readJson(path: string): unknown {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch (error) {
    throw new ConfigError(`${path}: ${(error as Error).message}`);
  }
}

/**
 * The module config at a package root: the `"rexc"` key of its `expo-module.config.json`, or `undefined` when
 * there is no such key and the package is not a Rexc module.
 */
export function readModuleConfig(packageRoot: string): ModuleConfig | undefined {
  const path = join(packageRoot, MODULE_CONFIG_FILE);
  if (!existsSync(path)) return undefined;
  const file = readJson(path);
  if (typeof file !== "object" || file === null || !(MODULE_CONFIG_KEY in file)) return undefined;
  return parse(moduleConfigSchema, (file as Record<string, unknown>)[MODULE_CONFIG_KEY], `${path} "${MODULE_CONFIG_KEY}"`);
}

export function readAppConfig(projectRoot: string): AppConfig {
  const path = join(projectRoot, "package.json");
  const pkg = readJson(path) as { rexc?: unknown };
  return parse(appConfigSchema, pkg.rexc ?? {}, `${path} "rexc"`);
}
