#!/usr/bin/env bash
# Reproducible Soroban contract builds and hash pinning.
#
# The pinned hashes live in deploy/contract-pins.json (override with
# ZENITH_CONTRACT_PINS). See docs/contract-builds.md for the full procedure.
#
#   contracts.sh check-manifest
#       Validate the manifest's structure (digest-pinned images, full
#       commits, well-formed hashes, no duplicates).
#
#   contracts.sh build <source-dir> <out-dir> <build-image> [--force]
#       Build every contract in <source-dir> inside <build-image> (which must
#       be pinned by digest) and write the WASM plus SHA256SUMS to <out-dir>.
#       Contracts whose source hash matches the pin are skipped unless
#       --force (or FORCE=1) is set.
#
#   contracts.sh reproduce <network>
#       For each pin on <network>: clone source_repo at source_commit twice,
#       build each clone from scratch in the pinned image, and require both
#       builds and the pin to agree byte-for-byte.
#
#   contracts.sh verify-artifact <name> <network> <wasm-file>
#       Refuse a local WASM whose hash is not the pinned one.
#
#   contracts.sh verify-deployed <network>
#       Fetch every deployed pinned contract with the Stellar CLI and compare
#       its on-chain WASM hash with the pin.
#
#   contracts.sh deploy <name> <network> <wasm-file> [stellar deploy args...]
#       verify-artifact, then `stellar contract deploy`, then confirm the
#       freshly deployed contract runs the pinned hash.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="${ZENITH_CONTRACT_PINS:-$ROOT/deploy/contract-pins.json}"
WASM_TARGET="${ZENITH_WASM_TARGET:-wasm32v1-none}"
STELLAR="${STELLAR_CLI:-stellar}"

# Force a rebuild even when a contract's source hash matches its pin.
# Set via --force on `build` or the FORCE=1 environment variable.
FORCE="${FORCE:-0}"

die() { echo "error: $*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is required"; }
sha256() { sha256sum "$1" | cut -d' ' -f1; }

need jq
need sha256sum

# Preflight: verify the Soroban / Stellar CLI is available before doing any
# work.  Commands that don't call the CLI (check-manifest, build) still
# benefit from an early, legible error rather than a raw "command not found"
# buried inside a long run.
if ! command -v "$STELLAR" >/dev/null 2>&1; then
  echo "error: Soroban CLI ('$STELLAR') not found on PATH." >&2
  echo "       Install the version documented in docs/contract-builds.md" >&2
  echo "       (see docs/contract-builds.md for the expected CLI version and setup steps)." >&2
  exit 1
fi

# Prints the manifest problems, one per line. Mirrors PinManifest::validate
# in src/contract_pins.rs so CI catches a bad pin without building Rust.
manifest_problems() {
  jq -r '
    def hex($n): type == "string" and test("^[0-9a-f]{\($n)}$");
    (if .schema_version != 1 then "schema_version must be 1" else empty end),
    (.contracts // [] | group_by([.name, .network])[] | select(length > 1)
      | "\(.[0].name)@\(.[0].network): duplicate pin"),
    (.contracts // [] | map(select(.contract_id)) | group_by([.contract_id, .network])[]
      | select(length > 1) | "\(.[0].contract_id): pinned twice on \(.[0].network)"),
    (.contracts // [] | .[] | "\(.name)@\(.network)" as $at |
      (if (.name // "") == "" then "contract with empty name" else empty end),
      (if (.network | IN("testnet","mainnet","futurenet","standalone")) then empty else "\($at): unknown network" end),
      (if (.wasm_sha256 | hex(64)) then empty else "\($at): wasm_sha256 must be 64 lower-case hex characters" end),
      (if (.source_commit | hex(40)) then empty else "\($at): source_commit must be a full 40-character commit hash" end),
      (if (.source_repo // "") == "" then "\($at): source_repo is required" else empty end),
      (if ((.build_image // "") | test("^[^@]+@sha256:[0-9a-f]{64}$")) then empty
       else "\($at): build_image must be pinned by digest (image@sha256:<64 hex>), not a tag" end),
      (if .artifact == null or (.artifact | test("^[^/]+\\.wasm$") and (contains("..") | not)) then empty
       else "\($at): artifact must be a bare *.wasm file name" end),
      (if .contract_id == null or (.contract_id | test("^C[A-Z0-9]{55}$")) then empty
       else "\($at): contract_id must be a 56-character C... strkey" end)
    )' "$MANIFEST"
}

check_manifest() {
  [[ -f "$MANIFEST" ]] || die "manifest not found: $MANIFEST"
  jq empty "$MANIFEST" 2>/dev/null || die "$MANIFEST is not valid JSON"
  local problems
  problems="$(manifest_problems)"
  if [[ -n "$problems" ]]; then
    echo "$problems" >&2
    die "contract pin manifest is invalid"
  fi
  echo "manifest ok: $(jq '.contracts | length' "$MANIFEST") pin(s) in $MANIFEST"
}

pin_field() { # <name> <network> <field>
  jq -r --arg n "$1" --arg net "$2" --arg f "$3" \
    '.contracts[] | select(.name == $n and .network == $net) | .[$f] // empty' "$MANIFEST"
}

artifact_name() { # <name> <network>
  local a
  a="$(pin_field "$1" "$2" artifact)"
  if [[ -n "$a" ]]; then echo "$a"; else echo "${1//-/_}.wasm"; fi
}

# Hash a contract's sources (Cargo.toml, Cargo.lock, and src/) so an unchanged
# contract can be skipped. Prints a single sha256 hex digest.
source_hash() { # <contract-dir>
  local dir="$1"
  (
    cd "$dir"
    {
      [[ -f Cargo.toml ]] && sha256sum Cargo.toml
      [[ -f Cargo.lock ]] && sha256sum Cargo.lock
      if [[ -d src ]]; then
        find src -type f -print0 | sort -z | xargs -0 -r sha256sum
      fi
    } | sha256sum | cut -d' ' -f1
  )
}

# Prints the pinned source hash for a contract, if the manifest records one.
pin_source_hash() { # <name> <network>
  pin_field "$1" "$2" source_hash
}

build() { # <source-dir> <out-dir> <image> [--force]
  local src="$1" out="$2" image="$3" force="$FORCE"
  if [[ "${4:-}" == "--force" ]]; then force=1; fi
  [[ "$image" =~ ^[^@]+@sha256:[0-9a-f]{64}$ ]] || die "build image must be pinned by digest: $image"
  [[ -f "$src/Cargo.lock" ]] || die "$src has no Cargo.lock; a reproducible build needs locked dependencies"
  need docker
  mkdir -p "$out"
  out="$(cd "$out" && pwd)"

  # Skip contracts whose sources match the pin unless a rebuild is forced.
  local built=0 skipped=0
  local contract_dir name hash pinned
  for contract_dir in "$src"/contracts/*/; do
    [[ -d "$contract_dir" ]] || continue
    name="$(basename "$contract_dir")"
    hash="$(source_hash "$contract_dir")"
    pinned="$(pin_source_hash "$name" "${NETWORK:-testnet}")"
    if [[ "$force" != 1 && -n "$pinned" && "$hash" == "$pinned" ]]; then
      echo "skip: $name (source hash $hash matches pin)"
      skipped=$((skipped + 1))
      continue
    fi
    built=$((built + 1))
  done
  if [[ "$built" == 0 && "$skipped" -gt 0 ]]; then
    echo "all $skipped contract(s) unchanged; nothing to build (use --force to rebuild)"
    return 0
  fi

  # Commit time, not wall-clock time, so embedded timestamps are stable.
  local epoch=0
  if git -C "$src" rev-parse HEAD >/dev/null 2>&1; then
    epoch="$(git -C "$src" log -1 --format=%ct)"
  fi

  # Fixed in-container paths (/build, /tmp/cargo-home) keep any embedded
  # paths identical across machines. RUSTFLAGS is cleared so the host
  # environment cannot leak into codegen.
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    -v "$(cd "$src" && pwd)":/build \
    -w /build \
    -e HOME=/tmp \
    -e CARGO_HOME=/tmp/cargo-home \
    -e RUSTUP_HOME=/usr/local/rustup \
    -e CARGO_INCREMENTAL=0 \
    -e RUSTFLAGS= \
    -e SOURCE_DATE_EPOCH="$epoch" \
    -e TARGET="$WASM_TARGET" \
    "$image" \
    sh -euc 'rustup target list --installed | grep -qx "$TARGET" \
               || { echo "image lacks the $TARGET target; bake it into the pinned image" >&2; exit 1; }
             cargo build --locked --release --target "$TARGET"'

  local wasm_dir="$src/target/$WASM_TARGET/release"
  compgen -G "$wasm_dir/*.wasm" >/dev/null || die "build produced no WASM in $wasm_dir"
  cp "$wasm_dir"/*.wasm "$out/"
  (cd "$out" && sha256sum ./*.wasm | sed 's#\./##' > SHA256SUMS)
  cat "$out/SHA256SUMS"
}

reprod

/* … truncated 4272 chars — edit only what you need near the top … */
