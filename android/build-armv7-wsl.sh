#!/bin/bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ndk=/opt/android-ndk/30.0.16248370
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"

# WSL1 needs the ELF loader explicitly for the large bundled NDK clang binary.
if [[ ! -e "$bin/clang-21.real" ]]; then
    mv "$bin/clang-21" "$bin/clang-21.real"
fi
cat >"$bin/clang-21" <<EOF
#!/bin/sh
exec /lib64/ld-linux-x86-64.so.2 $bin/clang-21.real -resource-dir=$ndk/toolchains/llvm/prebuilt/linux-x86_64/lib/clang/21 "\$@"
EOF
chmod +x "$bin/clang-21"

for suffix in clang clang++; do
    cat >"$bin/armv7a-linux-androideabi26-$suffix" <<EOF
#!/bin/bash
set -e
bin=$bin
args=()
for arg in "\$@"; do
    case "\$arg" in
        *.S|*.s)
            exec /usr/local/bin/desktop-ponies-$([ "$suffix" = clang ] && echo clang || echo clangxx)-armv7 "\$@"
            ;;
        --target=armv7-linux-androideabi) ;;
        *) args+=("\$arg") ;;
    esac
done
exec "\$bin/$suffix" --target=armv7a-linux-androideabi26 --sysroot=$ndk/toolchains/llvm/prebuilt/linux-x86_64/sysroot "\${args[@]}"
EOF
    chmod +x "$bin/armv7a-linux-androideabi26-$suffix"
done

cat >/usr/local/bin/ninja-skia <<'EOF'
#!/bin/sh
exec /usr/bin/ninja -j4 "$@"
EOF
chmod +x /usr/local/bin/ninja-skia

cat >/usr/local/bin/desktop-ponies-clang-armv7 <<'EOF'
#!/bin/bash
set -e
args=()
for arg in "$@"; do
    case "$arg" in
        --target=armv7-linux-androideabi) ;;
        *) args+=("$arg") ;;
    esac
done
exec /usr/bin/clang-21 "${args[@]}" --target=armv7a-linux-androideabi26
EOF
cat >/usr/local/bin/desktop-ponies-clangxx-armv7 <<'EOF'
#!/bin/bash
set -e
args=()
for arg in "$@"; do
    case "$arg" in
        --target=armv7-linux-androideabi) ;;
        *) args+=("$arg") ;;
    esac
done
exec /usr/bin/clang++-21 "${args[@]}" --target=armv7a-linux-androideabi26
EOF
chmod +x /usr/local/bin/desktop-ponies-clang-armv7 /usr/local/bin/desktop-ponies-clangxx-armv7

cd "$script_dir"
export ANDROID_NDK="$ndk"
export PATH="$bin:$PATH"
export ANDROID_HOME="${ANDROID_HOME:-/mnt/c/Users/user/Android/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$ANDROID_NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/armv7a-linux-androideabi26-clang"
export CLANGCC=/usr/local/bin/desktop-ponies-clang-armv7
export CLANGCXX=/usr/local/bin/desktop-ponies-clangxx-armv7
export CC_armv7_linux_androideabi=/usr/local/bin/desktop-ponies-clang-armv7
export CXX_armv7_linux_androideabi=/usr/local/bin/desktop-ponies-clangxx-armv7
export AR_armv7_linux_androideabi="$bin/llvm-ar"
export RANLIB_armv7_linux_androideabi="$bin/llvm-ranlib"
export BINDGEN_EXTRA_CLANG_ARGS_armv7_linux_androideabi=--target=armv7a-linux-androideabi26
export SKIA_NINJA_COMMAND=/usr/local/bin/ninja-skia
export CARGO_BUILD_JOBS=2

/root/.cargo/bin/cargo build \
  --manifest-path native/Cargo.toml \
  --target armv7-linux-androideabi \
  --target-dir /root/desktop-ponies-target-armv7 \
  --release

install -D \
  /root/desktop-ponies-target-armv7/armv7-linux-androideabi/release/libpony_motion.so \
  "$script_dir/app/src/main/jniLibs/armeabi-v7a/libpony_motion.so"
