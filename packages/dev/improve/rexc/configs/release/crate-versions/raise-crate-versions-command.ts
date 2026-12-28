import { defineCommand } from "@-/com.npmjs.citty-universal";
import { raiseCrateVersions } from "#raise-crate-versions";

/** `_raise-crate-versions [--minor]` */
export const raiseCrateVersionsCommand = defineCommand({
  meta: {
    name: "_raise-crate-versions",
    description: "Give each crate that changed since it was published a new version.",
  },
  args: {
    minor: {
      type: "boolean",
      default: false,
      description: "Raise the minor version: for a breaking change, or macros that need a new rexc",
    },
  },
  run({ args }) {
    const raised = raiseCrateVersions({ level: args.minor ? "minor" : "patch" });
    if (raised.length === 0) console.log("No crate needs a new version.");
    for (const { name, from, to } of raised) console.log(`${name} ${from} → ${to}`);
  },
});
