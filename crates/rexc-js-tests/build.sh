#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
api="$root/repos.gen/expo-modules-v2-android/api"
cpp="$api/src/main/cpp"
rexc_jsi="$root/rexc-apple/Sources"
out="$PWD/target/${1:-desktop}"
mkdir -p "$out"
version=260318099.0.9
cache="${GRADLE_USER_HOME:-$HOME/.gradle}/caches/modules-2/files-2.1"
hermes=( "$cache"/com.facebook.hermes/hermes-android/"$version"/*/*-release.aar )
unzip -qo "${HERMES_AAR:-${hermes[0]}}" 'prefab/modules/hermesvm/include/*' -d "$out"
flags=(-std=c++20 -O3 -DNDEBUG -I"$cpp" -I"$rexc_jsi" -I"$out/prefab/modules/hermesvm/include")
# Compile the same bridge sources together to keep the standalone build small.
printf '#include "%s"\n' "$rexc_jsi"/rexc-jsi/*.cpp > "$out/Bridge.cpp"
case "${1:-desktop}" in
  desktop|allocations|sanitize)
    if [[ ${1:-desktop} == sanitize ]]; then
      flags+=(-O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer)
    fi
    if [[ ! -d "$api/build/hermes-env-jsi" || ! -d "$api/build/hermes-env-libs" ]]; then
      (cd "$root" && ./gradlew --max-workers=2 :api:unpackHermesEnvJsi :api:unpackHermesEnvLibs)
    fi
    if [[ ${1:-desktop} == allocations ]]; then
      flags+=(-DREXC_CHECK_ALLOCATIONS AllocationCheck.cpp)
      cargo build --release -j2 --locked --features allocation-check
    else
      cargo build --release -j2 --locked
    fi
    libs="$api/build/hermes-env-libs"
    clang++ "${flags[@]}" -I"$api/build/hermes-env-jsi" Runner.cpp "$out/Bridge.cpp" \
      target/release/librexc_js_tests.a -L"$libs" -lhermes-test-env -Wl,-rpath,"$libs" -o "$out/rexc"
    ;;
  android)
    react=( "$cache"/com.facebook.react/react-android/0.89.0/*/*-release.aar )
    unzip -qo "${REACT_AAR:-${react[0]}}" 'prefab/modules/jsi/include/*' -d "$out"
    unzip -qjo "${REACT_AAR:-${react[0]}}" 'jni/arm64-v8a/libjsi.so' 'jni/arm64-v8a/libfbjni.so' 'jni/arm64-v8a/libc++_shared.so' -d "$out"
    unzip -qjo "${HERMES_AAR:-${hermes[0]}}" 'jni/arm64-v8a/libhermesvm.so' -d "$out"
    ndk=${ANDROID_NDK_HOME:-$HOME/Library/Android/sdk/ndk/28.2.13676358}
    bin="$ndk/toolchains/llvm/prebuilt/darwin-x86_64/bin"
    fbjni=( "$cache"/com.facebook.fbjni/fbjni/0.8.1/*/*.aar )
    unzip -qo "${fbjni[0]}" 'prefab/modules/fbjni/include/*' -d "$out"
    flags+=(-I"$out/prefab/modules/fbjni/include" NativeFinalizers.cpp)
    # Keep fbjni's unused libandroid dependency from bringing system libcrypto
    # and its conflicting sdallocx into this native-only process.
    "$bin/aarch64-linux-android26-clang" -shared -Wl,-soname,libandroid.so -x c /dev/null -o "$out/libandroid.so"
    cargo build --release -j2 --locked --target aarch64-linux-android
    "$bin/aarch64-linux-android26-clang++" "${flags[@]}" -I"$out/prefab/modules/jsi/include" \
      Runner.cpp "$out/Bridge.cpp" target/aarch64-linux-android/release/librexc_js_tests.a \
      -Wl,--export-dynamic -L"$out" -lhermesvm -ljsi -ldl -llog -o "$out/rexc"
    "$bin/llvm-strip" "$out/rexc"
    ;;
  *) echo 'expected desktop, allocations, sanitize or android' >&2; exit 2 ;;
esac

hermesc=${HERMESC:-$PWD/target/package/hermesc/osx-bin/hermesc}
if [[ ! -x "$hermesc" ]]; then
  (cd target && tar -xzf "$(npm pack --silent "hermes-compiler@$version")" package/hermesc/osx-bin/hermesc)
fi
for source in test drift; do
  bun build "$source.js" --target=browser --outfile="$out/$source.js"
  "$hermesc" -O -emit-binary -out "$out/$source.hbc" "$out/$source.js"
done
for source in bench lifetimes gate reentrancy leaks; do
  "$hermesc" -O -emit-binary -out "$out/$source.hbc" "$source.js"
done
if [[ ${1:-desktop} != android ]]; then
  "$out/rexc" "$out/test.hbc" --reload
  "$out/rexc" "$out/drift.hbc" --reload
  "$out/rexc" "$out/gate.hbc" --gate
  "$out/rexc" "$out/reentrancy.hbc" --async
  "$out/rexc" "$out/leaks.hbc"
fi
