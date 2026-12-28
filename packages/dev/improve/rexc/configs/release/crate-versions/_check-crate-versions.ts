#!/usr/bin/env bun
/** `_check-crate-versions`: fails when a release would skip a changed crate, or publish an unchanged one again. */
import { runMain } from "@-/com.npmjs.citty-universal";
import { checkCrateVersionsCommand } from "#check-crate-versions-command";

await runMain(checkCrateVersionsCommand);
