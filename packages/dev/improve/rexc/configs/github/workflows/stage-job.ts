import { ACTIONS, downloadArtifactStep, setupNodeStep, sh, uploadArtifactStep } from "wac-fest";
import { workspaceSteps } from "#workspace-steps";

/**
 * Builds `@improvelabs/rexc` and its platform packages from the build jobs' artifacts, verifies them, and packs them
 * into the artifact `rexc-npm-tarballs`, which the publish job publishes.
 */
export const stageJob = {
  name: "Stage and verify @improvelabs/rexc",
  needs: ["build-codegen", "build-apple"],
  "runs-on": "ubuntu-24.04",
  steps: [
    // The package carries the upstream repositories' licenses, and Android sources from repos.gen.
    ...workspaceSteps([setupNodeStep("26"), { name: "Set up Bun", uses: ACTIONS.setupBun }]),
    downloadArtifactStep("artifacts"),
    {
      name: "Stage codegen binaries",
      run: sh`
        mkdir -p codegen
        for dir in artifacts/codegen-*; do
          id="\${dir#artifacts/codegen-}"
          mkdir -p "codegen/$id"
          cp -a "$dir"/. "codegen/$id/"
        done
      `,
    },
    {
      name: "Build and stage packages",
      "working-directory": "hosts/node",
      run: sh`
        bun install --frozen-lockfile
        ARGS=(--macros "$GITHUB_WORKSPACE/artifacts/rexc-macros/RexcMacros" --codegen-dir "$GITHUB_WORKSPACE/codegen")
        ./node_modules/.bin/tsc -p tsconfig.build.json
        bun scripts/package.ts "\${ARGS[@]}"
      `,
    },
    {
      name: "Verify staged packages",
      "working-directory": "hosts/node",
      run: sh`
        node dist/bin/rexc.js --help
        export REXC_CODEGEN="$PWD/dist/platforms/linux-x64/bin/rexc-codegen"
        node dist/bin/rexc.js autolinking verify --project __tests__/autolinking/app
        bun test __tests__/autolinking.test.ts
        test -x dist/apple/bin/RexcMacros
        test -f dist/apple/Package.swift
        test -f dist/apple/RexcNodeAPI/Runtime.swift
        test -f dist/apple/RexcCNodeAPI/module.modulemap
        test -f dist/android/cpp/CMakeLists.txt
        test -f dist/android/testing/settings.gradle.kts
        npm pack ./dist --dry-run
        for dir in dist/platforms/*; do
          test -f "$dir/package.json"
          ls "$dir/bin/"
        done
      `,
    },
    {
      name: "Pack tarballs for artifact upload",
      "working-directory": "hosts/node",
      run: sh`
        set -euo pipefail
        mkdir -p tarballs
        for dir in dist/platforms/*; do
          npm pack "$dir" --pack-destination tarballs
        done
        npm pack ./dist --pack-destination tarballs

        tar_entry_mode() {
          tar -tvzf "$1" | awk -v want="$2" '$NF == want && !found { print $1; found = 1 }'
        }

        require_present() {
          local tgz="$1" path="$2"
          local perms
          perms="$(tar_entry_mode "$tgz" "$path")"
          if [ -z "$perms" ]; then
            echo "::error::$tgz: missing $path"
            exit 1
          fi
        }

        require_exec() {
          local tgz="$1" path="$2"
          local perms
          perms="$(tar_entry_mode "$tgz" "$path")"
          if [ -z "$perms" ]; then
            echo "::error::$tgz: missing $path"
            exit 1
          fi
          case "$perms" in
            -rwx*) ;;
            *)
              echo "::error::$tgz: $path not executable (mode $perms)"
              exit 1
              ;;
          esac
        }

        for tgz in ./tarballs/*.tgz; do
          pkg_name="$(tar -xOzf "$tgz" package/package.json | node -pe "JSON.parse(fs.readFileSync(0,'utf8')).name")"
          if [ "$pkg_name" = "@improvelabs/rexc" ]; then
            require_exec "$tgz" package/apple/bin/RexcMacros
          elif [ "$pkg_name" = "@improvelabs/rexc-win32-x64" ]; then
            require_present "$tgz" package/bin/rexc-codegen.exe
          else
            require_exec "$tgz" package/bin/rexc-codegen
          fi
        done
      `,
    },
    uploadArtifactStep("rexc-npm-tarballs", "hosts/node/tarballs"),
  ],
};
