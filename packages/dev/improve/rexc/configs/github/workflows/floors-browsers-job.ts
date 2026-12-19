import { checkoutStep, setupBunStep, setupNodeStep, sh, uploadArtifactStep } from "wac-fest";

/** Headless browser Wasm floors (Chromium, Firefox, WebKit) via Playwright + mitata in parallel. */
export const floorsBrowsersJob = {
  name: "Floors: Browser (${{ matrix.browser }})",
  "runs-on": "ubuntu-24.04",
  "timeout-minutes": 30,
  strategy: {
    "fail-fast": false,
    matrix: { browser: ["chromium", "firefox", "webkit"] },
  },
  steps: [
    checkoutStep(),
    setupNodeStep("26"),
    setupBunStep("1.4.5"),
    {
      name: "Install clang, lld and wabt",
      run: "sudo apt-get update -qq && sudo apt-get install -y -qq clang lld wabt",
    },
    {
      name: "Install Playwright browser and build wasm modules",
      "working-directory": "floors/js",
      run: sh`
        bun install --frozen-lockfile
        npx playwright install --with-deps \${{ matrix.browser }}
        mkdir -p build
        clang --target=wasm32 -O3 -nostdlib -fno-builtin -Wl,--no-entry -Wl,--export-dynamic -Wl,--import-undefined \
          -Wl,--initial-memory=16777216 wasm/floor.c -o build/floor.wasm
        wat2wasm wasm/jsstring.wat -o build/jsstring.wasm
        wat2wasm wasm/tiny.wat -o build/tiny.wasm
      `,
    },
    {
      name: "Run ${{ matrix.browser }} Wasm benchmarks",
      "working-directory": "floors/js",
      run: sh`
        TRIALS="\${{ inputs.trials || '3' }}"
        node run.mjs --suite=browsers --browsers=\${{ matrix.browser }} --trials="$TRIALS" --out-dir=results/ci-\${{ matrix.browser }}
        cat results/ci-\${{ matrix.browser }}/wasm-\${{ matrix.browser }}.md >> "$GITHUB_STEP_SUMMARY"
      `,
    },
    uploadArtifactStep("floors-browser-${{ matrix.browser }}", "floors/js/results/ci-${{ matrix.browser }}"),
  ],
};
