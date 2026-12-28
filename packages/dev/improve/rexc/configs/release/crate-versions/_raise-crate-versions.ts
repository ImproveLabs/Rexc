#!/usr/bin/env bun
/** `_raise-crate-versions`: gives each crate that changed since it was published a new version. */
import { runMain } from "@-/com.npmjs.citty-universal";
import { raiseCrateVersionsCommand } from "#raise-crate-versions-command";

await runMain(raiseCrateVersionsCommand);
