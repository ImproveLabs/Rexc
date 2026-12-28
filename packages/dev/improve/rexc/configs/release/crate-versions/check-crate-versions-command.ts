import { defineCommand } from "@-/com.npmjs.citty-universal";
import { reportProblems } from "@-/dev.improve.rexc.configs.release.releases";
import { checkCrateVersions } from "#check-crate-versions";

/** `_check-crate-versions [--ref <commit>]` */
export const checkCrateVersionsCommand = defineCommand({
  meta: {
    name: "_check-crate-versions",
    description:
      "Check that the crates that changed since they were published have new versions, and no others.",
  },
  args: {
    ref: {
      type: "string",
      default: "HEAD",
      description: "The commit to check, as it would be released",
    },
  },
  async run({ args }) {
    try {
      const { crates, problems } = await checkCrateVersions({ ref: args.ref });
      for (const { name, version, publishedBy } of crates) {
        console.log(
          `${name} ${version}: ${publishedBy === undefined ? "new in this release" : `published by ${publishedBy}`}`,
        );
      }
      if (problems.length === 0) return;
      reportProblems(problems);
    } catch (error) {
      console.error(error instanceof Error ? error.message : error);
    }
    process.exitCode = 1;
  },
});
