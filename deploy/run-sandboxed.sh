#!/bin/bash
# Ejecuta UN comando de run_command del Motor (MASD-0023-0006-026) dentro de un contenedor
# Docker real, en vez de correrlo directo en el host como el usuario "masd". Este script es
# root-owned y solo "masd" puede invocarlo, vía sudo, con NOPASSWD restringido a esta ruta
# exacta (ver /etc/sudoers.d/masd-sandbox) — "masd" nunca tiene acceso directo al socket de
# Docker (eso equivaldria a darle root: cualquiera con "docker run -v /:/host" puede montar el
# disco entero). Este script es el UNICO punto que decide como se arma el "docker run": limites
# de memoria/CPU/PIDs, red restringida, rootfs de solo lectura, sin capabilities, sin escalar
# privilegios adentro del contenedor. "masd" no elige ninguna de esas flags.
set -euo pipefail

WORKTREES_ROOT="/opt/masd/worktrees"
IMAGEN="node:20-alpine"
RED="masd-sandbox"

if [ $# -lt 2 ]; then
  echo "uso: run-sandboxed.sh <worktree_absoluto> <comando> [args...]" >&2
  exit 2
fi

WORKTREE="$1"; shift

# Defensa en profundidad: aunque quien invoca este script (file_tools.py, vía sudo) ya valida
# el comando contra ALLOWED_COMMANDS antes de llegar aca, este script vuelve a exigir que el
# worktree sea real y este DENTRO de /opt/masd/worktrees — nunca el repo principal, nunca una
# ruta arbitraria pasada por error o por un bug en la capa de arriba.
WORKTREE_REAL=$(realpath -e "$WORKTREE" 2>/dev/null) || { echo "ERROR: worktree inexistente: $WORKTREE" >&2; exit 3; }
case "$WORKTREE_REAL" in
  "$WORKTREES_ROOT"/*) ;;
  *) echo "ERROR: worktree fuera de $WORKTREES_ROOT: $WORKTREE_REAL" >&2; exit 3 ;;
esac

# La imagen y los limites los decide ESTE script segun el primer argumento (masd no elige flags).
MEM=768m; CPUS=1
EXTRA=()
case "$1" in
  cargo)
    IMAGEN="masd-sandbox-rust"; MEM=2g; CPUS=2
    EXTRA=(-v masd-cargo-cache:/cache/cargo -e CARGO_HOME=/cache/cargo
           -e PATH=/usr/local/cargo/bin:/usr/local/bin:/usr/bin:/bin -e RUSTUP_HOME=/usr/local/rustup
           -e CARGO_TARGET_DIR=/workspace/target -e CARGO_BUILD_JOBS=2) ;;
  python|python3)
    IMAGEN="masd-sandbox-python"; MEM=1g; CPUS=1
    EXTRA=(-v masd-pip-cache:/cache/pip -e PIP_CACHE_DIR=/cache/pip -e PIP_TARGET=/workspace/.pydeps
           -e PYTHONPATH=/workspace/.pydeps -e PYTHONDONTWRITEBYTECODE=1 -e PIP_DISABLE_PIP_VERSION_CHECK=1) ;;
esac

exec docker run --rm \
  --name "masd-sbx-$$-$(date +%s%N)" \
  --network "$RED" \
  --memory="$MEM" --memory-swap="$MEM" --cpus="$CPUS" --pids-limit=512 \
  --user "$(id -u masd):$(id -g masd)" \
  --cap-drop=ALL --security-opt=no-new-privileges \
  --read-only --tmpfs /tmp:rw,exec,size=512m \
  -e HOME=/tmp -e NPM_CONFIG_CACHE=/tmp/.npm \
  "${EXTRA[@]}" \
  -v "$WORKTREE_REAL:/workspace" \
  -w /workspace \
  "$IMAGEN" "$@"
