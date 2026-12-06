#!/bin/bash
set -euo pipefail

bin=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
cat >"$bin/clang-21" <<'EOF'
#!/bin/sh
exec /lib64/ld-linux-x86-64.so.2 /opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin/clang-21.real -resource-dir=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/lib/clang/21 "$@"
EOF
chmod +x "$bin/clang-21"
"$bin/clang" -print-resource-dir
"$bin/armv7a-linux-androideabi26-clang" -x c -c /dev/null -o /tmp/probe-armv7.o
