import { checkoutStep, requireCommitOnBranchStep, sh } from "wac-fest";

/**
 * Publishes any missing Rexc crates (`rexc-decl`, `rexc-buffer`, `rexc-macros`, `rexc-codegen`, `rexc`) to
 * crates.io in dependency order via OIDC trusted publishing (`rust-lang/crates-io-auth-action@v1`, no long-lived token).
 * Skips any crate whose current version in `crates/<name>/Cargo.toml` is already on crates.io.
 */
export const publishCratesJob = {
  name: "Publish to crates.io",
  needs: "check-android-version",
  if: "github.event_name == 'push' && github.ref == 'refs/heads/production'",
  "runs-on": "ubuntu-24.04",
  "timeout-minutes": 30,
  environment: "crates-io",
  permissions: { contents: "read", "id-token": "write" },
  steps: [
    checkoutStep({ with: { "fetch-depth": 0 } }),
    requireCommitOnBranchStep("trunk"),
    {
      name: "Check which crates are missing on crates.io",
      id: "check",
      run: sh`
        set -euo pipefail
        CRATES=(rexc-decl rexc-buffer rexc-macros rexc-codegen rexc)
        missing=()

        for crate in "\${CRATES[@]}"; do
          version="$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["package"]["version"])' "crates/$crate/Cargo.toml")"
          code="$(curl -s -o /dev/null -w '%{http_code}' -H "User-Agent: ImproveLabs-Rexc-Release" "https://crates.io/api/v1/crates/$crate/$version")"
          case "$code" in
            200) echo "Skip $crate@$version (already on crates.io)" ;;
            404)
              echo "Missing: $crate@$version"
              missing+=("$crate:$version")
              ;;
            *)
              echo "::error::Unexpected HTTP $code checking crates.io for $crate@$version"
              exit 1
              ;;
          esac
        done

        if [ "\${#missing[@]}" -gt 0 ]; then
          echo "has_missing=true" >> "$GITHUB_OUTPUT"
          echo "missing=$(IFS=' '; echo "\${missing[*]}")" >> "$GITHUB_OUTPUT"
        else
          echo "has_missing=false" >> "$GITHUB_OUTPUT"
          echo "All Rexc crates are already published on crates.io."
        fi
      `,
    },
    {
      name: "Set up Rust",
      if: "steps.check.outputs.has_missing == 'true'",
      uses: "dtolnay/rust-toolchain@stable",
    },
    {
      name: "Authenticate with crates.io",
      if: "steps.check.outputs.has_missing == 'true'",
      id: "auth",
      uses: "rust-lang/crates-io-auth-action@v1",
    },
    {
      name: "Publish missing crates in dependency order",
      if: "steps.check.outputs.has_missing == 'true'",
      "working-directory": "crates",
      env: {
        CARGO_REGISTRY_TOKEN: "${{ steps.auth.outputs.token }}",
        MISSING: "${{ steps.check.outputs.missing }}",
      },
      run: sh`
        set -euo pipefail
        wait_for_crate() {
          local crate="$1" version="$2" attempt code
          for attempt in $(seq 1 30); do
            code="$(curl -s -o /dev/null -w '%{http_code}' -H "User-Agent: ImproveLabs-Rexc-Release" "https://crates.io/api/v1/crates/$crate/$version")"
            if [ "$code" = 200 ]; then
              return 0
            fi
            echo "Waiting for $crate@$version on crates.io ($attempt/30, HTTP $code)..."
            sleep 10
          done
          echo "::error::$crate@$version did not appear on crates.io in time"
          return 1
        }

        for entry in $MISSING; do
          crate="\${entry%%:*}"
          version="\${entry#*:}"
          echo "=== Publishing $crate@$version ==="
          cargo publish --locked -p "$crate"
          wait_for_crate "$crate" "$version"
        done
      `,
    },
  ],
};
