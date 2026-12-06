#!/bin/bash
set -euo pipefail

bin=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
cat >"$bin/armv7a-linux-androideabi26-clang" <<'EOF'
#!/bin/bash
set -e
bin=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
args=()
for arg in "$@"; do
    case "$arg" in
        --target=armv7-linux-androideabi) ;;
        *) args+=("$arg") ;;
    esac
done
exec "$bin/clang" --target=armv7a-linux-androideabi26 "${args[@]}"
EOF
chmod +x "$bin/armv7a-linux-androideabi26-clang"
cat >"$bin/armv7a-linux-androideabi26-clang++" <<'EOF'
#!/bin/bash
set -e
bin=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
args=()
for arg in "$@"; do
    case "$arg" in
        --target=armv7-linux-androideabi) ;;
        *) args+=("$arg") ;;
    esac
done
exec "$bin/clang++" --target=armv7a-linux-androideabi26 "${args[@]}"
EOF
chmod +x "$bin/armv7a-linux-androideabi26-clang++"
"$bin/armv7a-linux-androideabi26-clang" -x c -c /dev/null -o /tmp/probe-armv7.o
"$bin/armv7a-linux-androideabi26-clang++" -x c++ -c /dev/null -o /tmp/probe-armv7-cpp.o
