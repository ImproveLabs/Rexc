import { defineCommand } from "@-/com.npmjs.citty-universal";
import { checkAndroidVersion } from "#check-android-version";

/** `_check-android-version [--ref <commit>]` */
export const checkAndroidVersionCommand = defineCommand({
  meta: {
    name: "_check-android-version",
    description: "Check that Android sources changed since they were published have a new version.",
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
      const { version, problems, comparedWith } = await checkAndroidVersion({ ref: args.ref });
      if (problems.length === 0) {
        console.log(
          comparedWith === undefined
            ? `The Android library ${version} is not on Maven Central yet: this release publishes it.`
            : `The Android library ${version} is on Maven Central, and its sources have not changed since ${comparedWith}.`,
        );
        return;
      }
      for (const problem of problems) {
        if (process.env.GITHUB_ACTIONS === "true") {
          // A workflow command is one line.
          console.log(`::error::${problem.replaceAll("%", "%25").replaceAll("\n", "%0A")}`);
        } else {
          console.error(problem);
        }
      }
    } catch (error) {
      console.error(error instanceof Error ? error.message : error);
    }
    process.exitCode = 1;
  },
});
