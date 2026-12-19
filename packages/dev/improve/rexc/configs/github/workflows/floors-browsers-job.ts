import { checkoutStep, setupBunStep, setupNodeStep, sh, uploadArtifactStep } from "wac-fest";

/**
 * Headless browser Wasm floors (Chromium, Firefox, WebKit) via Playwright + mitata in parallel.
 * Chromium and Firefox run on ubuntu-24.04; WebKit runs on macos-26 (native Apple WebKit rather
 * than Linux WPE WebKit, which throttles headless Worker IPC to 60 Hz).
 */
export const floorsBrowsersJob = {
  name: "Floors: Browser (${{ matrix.browser }})",
  "runs-on": "${{ matrix.os }}",
  "timeout-minutes": 30,
  strategy: {
    "fail-fast": false,
    matrix: {
      include: [
        { browser: "chromium", os: "ubuntu-24.04" },
        { browser: "firefox", os: "ubuntu-24.04" },
        { browser: "webkit", os: "macos-26" },
      ],
    },
  },
  steps: [
    checkoutStep(),
    setupNodeStep("26"),
    setupBunStep("1.4.5"),
    {
      name: "Install clang, lld and wabt (Linux)",
      if: "runner.os == 'Linux'",
      run: "sudo apt-get update -qq && sudo apt-get install -y -qq clang lld wabt",
    },
    {
      name: "Install llvm, lld and wabt (macOS)",
      if: "runner.os == 'macOS'",
      run: "brew install llvm lld wabt",
    },
    {
      name: "Install Playwright browser and build wasm modules",
      "working-directory": "floors/js",
      run: sh`
        bun install --frozen-lockfile
        if [ "$(uname -s)" = "Darwin" ]; then
          npx playwright install \${{ matrix.browser }}
          export PATH="$(brew --prefix llvm)/bin:$(brew --prefix lld)/bin:$PATH"
        else
          npx playwright install --with-deps \${{ matrix.browser }}
        fi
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
