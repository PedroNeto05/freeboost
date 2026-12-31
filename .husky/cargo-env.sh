# Carregado pelos hooks do husky (não é um hook). O sh do Git for Windows nem sempre herda o PATH
# do rustup/scoop, então procura o cargo nos lugares comuns antes de desistir.

to_unix_path() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -u "$1"; else printf '%s' "$1"; fi
}

if ! command -v cargo >/dev/null 2>&1; then
  if [ -n "${CARGO_HOME:-}" ]; then
    PATH="$(to_unix_path "$CARGO_HOME")/bin:$PATH"
  fi
  for dir in \
    "$HOME/.cargo/bin" \
    "$HOME/scoop/shims" \
    "$HOME/scoop/persist/rustup/.cargo/bin" \
    "$HOME/scoop/persist/rustup-msvc/.cargo/bin"; do
    if [ -d "$dir" ]; then PATH="$PATH:$dir"; fi
  done
  export PATH
fi

# O rustup do scoop guarda os toolchains fora de ~/.rustup.
if [ -z "${RUSTUP_HOME:-}" ] && [ ! -d "$HOME/.rustup" ]; then
  for dir in "$HOME/scoop/persist/rustup-msvc/.rustup" "$HOME/scoop/persist/rustup/.rustup"; do
    if [ -d "$dir" ]; then
      RUSTUP_HOME="$dir"
      export RUSTUP_HOME
      break
    fi
  done
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo "husky - cargo não encontrado no PATH; instale o Rust (rustup) ou adicione o cargo ao PATH." >&2
fi
