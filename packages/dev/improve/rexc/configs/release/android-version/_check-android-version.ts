#!/usr/bin/env bun
/** `_check-android-version`: fails when a release would pair new Android sources with an older Android library. */
import { runMain } from "@-/com.npmjs.citty-universal";
import { checkAndroidVersionCommand } from "#check-android-version-command";

await runMain(checkAndroidVersionCommand);
