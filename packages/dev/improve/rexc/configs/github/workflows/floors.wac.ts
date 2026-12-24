import { defineWorkflow } from "wac-fest";
import { floorsAppleJob } from "./floors-apple-job.ts";
import { floorsArtEmulatorJob } from "./floors-art-emulator-job.ts";
import { floorsBrowsersJob } from "./floors-browsers-job.ts";
import { floorsHotspotJob } from "./floors-hotspot-job.ts";
import { floorsJsJob } from "./floors-js-job.ts";
import { floorsRustCallgrindJob } from "./floors-rust-callgrind-job.ts";
import { floorsSummaryJob } from "./floors-summary-job.ts";

/**
 * Runs Rexc's cross-platform floor benchmark suites on GitHub Actions:
 * - Apple (Divan + libmalloc) & desktop Hermes on `macos-26` (arm64)
 * - Rust Callgrind instruction counts, HotSpot JMH (`-prof gc`), Android ART x86_64 KVM emulator
 *   (`androidx.benchmark`), Bun/Node/Wasm (mitata), and Chromium/Firefox/WebKit (Playwright + mitata)
 *   on `ubuntu-24.04`.
 */
export const floorsWorkflow = defineWorkflow("floors", {
  name: "Floor Benchmarks",
  on: {
    workflow_dispatch: {
      inputs: {
        trials: {
          description: "Independent trials / JMH forks per suite",
          required: false,
          default: "3",
          type: "string",
        },
      },
    },
    schedule: [{ cron: "0 7 * * *" }],
    push: {
      branches: ["trunk"],
      paths: ["floors/**"],
    },
  },
  concurrency: { group: "floors-${{ github.ref }}", "cancel-in-progress": false },
  jobs: {
    apple: floorsAppleJob,
    "rust-callgrind": floorsRustCallgrindJob,
    hotspot: floorsHotspotJob,
    "art-emulator": floorsArtEmulatorJob,
    js: floorsJsJob,
    browsers: floorsBrowsersJob,
    summary: floorsSummaryJob,
  },
});
