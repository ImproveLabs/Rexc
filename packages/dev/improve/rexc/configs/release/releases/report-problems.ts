/** Prints why a commit must not be released: as errors of the run in GitHub Actions, and as text elsewhere. */
export function reportProblems(problems: readonly string[]): void {
  for (const problem of problems) {
    if (process.env.GITHUB_ACTIONS === "true") {
      // A workflow command is one line.
      console.log(`::error::${problem.replaceAll("%", "%25").replaceAll("\n", "%0A")}`);
    } else {
      console.error(problem);
    }
  }
}
