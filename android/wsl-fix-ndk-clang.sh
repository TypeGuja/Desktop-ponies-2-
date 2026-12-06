#!/bin/bash
set -euo pipefail

bin=/opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin
mv "$bin/clang-21" "$bin/clang-21.real"
cat >"$bin/clang-21" <<'EOF'
#!/bin/sh
exec /lib64/ld-linux-x86-64.so.2 /opt/android-ndk/30.0.16248370/toolchains/llvm/prebuilt/linux-x86_64/bin/clang-21.real "$@"
EOF
chmod +x "$bin/clang-21"
"$bin/clang" --version
