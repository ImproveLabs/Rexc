import {
  checkoutStep,
  downloadArtifactStep,
  requireCommitOnBranchStep,
  requireNpmTrustedPublishingStep,
  setupNodeStep,
  sh,
} from "wac-fest";

/**
 * Publishes the staged tarballs to npm through trusted publishing (OIDC, no token), the platform packages before
 * `@improvelabs/rexc`, which depends on them, and tags the commit `v<version>`. Only a push to `production` publishes;
 * a manual run stops after staging. A version already on npm is skipped.
 */
export const publishJob = {
  name: "Publish to npm",
  needs: ["check-android-version", "stage"],
  if: "github.event_name == 'push' && github.ref == 'refs/heads/production'",
  "runs-on": "ubuntu-24.04",
  environment: "npm",
  permissions: { contents: "write", "id-token": "write" },
  steps: [
    checkoutStep({ with: { "fetch-depth": 0 } }),
    setupNodeStep("26"),
    requireNpmTrustedPublishingStep(),
    requireCommitOnBranchStep("trunk"),
    downloadArtifactStep("tarballs", { name: "rexc-npm-tarballs" }),
    {
      name: "Publish platform packages and @improvelabs/rexc",
      run: sh`
        set -euo pipefail
        pkg_field() {
          tar -xOzf "$1" package/package.json | node -pe "JSON.parse(fs.readFileSync(0,'utf8')).$2"
        }

        wait_for_npm_version() {
          local name="$1" version="$2"
          local attempt
          for attempt in $(seq 1 60); do
            if npm view "\${name}@\${version}" version >/dev/null 2>&1; then
              return 0
            fi
            echo "Waiting for \${name}@\${version} on npm (\${attempt}/60)..."
            sleep 30
          done
          return 1
        }

        main_tgz=""
        main_version=""
        platform_tgzs=()

        for tgz in ./tarballs/*.tgz; do
          name="$(pkg_field "$tgz" name)"
          if [ "$name" = "@improvelabs/rexc" ]; then
            main_tgz="$tgz"
            main_version="$(pkg_field "$tgz" version)"
          else
            platform_tgzs+=("$tgz")
          fi
        done

        if [ -z "$main_tgz" ] || [ -z "$main_version" ]; then
          echo "::error::Main @improvelabs/rexc tarball missing from artifact"
          exit 1
        fi

        echo "Release version: $main_version"

        mapfile -t platform_tgzs < <(printf '%s\n' "\${platform_tgzs[@]}" | sort)

        for tgz in "\${platform_tgzs[@]}"; do
          name="$(pkg_field "$tgz" name)"
          version="$(pkg_field "$tgz" version)"
          if npm view "\${name}@\${version}" version >/dev/null 2>&1; then
            echo "Skip \${name}@\${version} (already on npm)"
          else
            npm publish "$tgz" --access public
          fi
        done

        if npm view "@improvelabs/rexc@\${main_version}" version >/dev/null 2>&1; then
          echo "Skip @improvelabs/rexc@\${main_version} (already on npm)"
        else
          npm publish "$main_tgz" --access public
        fi

        if wait_for_npm_version "@improvelabs/rexc" "\${main_version}"; then
          TAG="v\${main_version}"
          if git rev-parse "refs/tags/\${TAG}" >/dev/null 2>&1; then
            echo "Tag \${TAG} already exists"
          else
            git tag "\${TAG}" "\${GITHUB_SHA}"
            git push origin "refs/tags/\${TAG}"
          fi
        else
          echo "::error::@improvelabs/rexc@\${main_version} is not on npm after publish"
          exit 1
        fi
      `,
    },
  ],
};
