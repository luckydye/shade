#!/usr/bin/env bash
# Check shade-lib's public API against shade-lib/public-api.txt, so API
# changes are deliberate. `--update` rewrites the file after a deliberate
# change.
#
# Lists every public item by path, with the public fields, variants and
# inherent methods of public types and the signature of every function.
# Uses rustdoc's JSON output (unstable; RUSTC_BOOTSTRAP lets stable emit it).
set -euo pipefail

cd "$(dirname "$0")/.."
snapshot=shade-lib/public-api.txt

RUSTC_BOOTSTRAP=1 cargo rustdoc -q -p shade-lib --lib -- \
  -Z unstable-options --output-format json
json=target/doc/shade_lib.json

current=$(jq -r '
  # Signatures without rustdoc ids, which change with unrelated code.
  def plain: walk(if type == "object" then del(.id) else . end) | tojson;
  def sig($item): $item.inner.function | (.sig // .decl) | plain;
  # A variant with its field ids replaced by the types of the fields.
  def variant($doc):
    def field: if . == null then null else $doc.index[tostring].inner.struct_field end;
    .kind |= (if type == "object" and .tuple then .tuple |= map(field)
              elif type == "object" and .struct then .struct.fields |= map(field)
              else . end)
    | plain;
  . as $doc
  | [ .paths | to_entries[] | select(.value.crate_id == 0)
      | select(.value.kind != "variant" and .value.kind != "struct_field") | .key as $id
      | (.value.path | join("::")) as $path
      | .value.kind as $kind
      | ($doc.index[$id]) as $item
      | if $item == null then "\($path) \($kind)"
        elif $kind == "function" then "\($path) fn \(sig($item))"
        else
          "\($path) \($kind)",
          ( $item.inner.struct.kind.plain.fields // []
            | .[] | $doc.index[tostring]
            | select(.visibility == "public")
            | "\($path)::\(.name) field \(.inner.struct_field | plain)" ),
          ( $item.inner.enum.variants // []
            | .[] | $doc.index[tostring]
            | "\($path)::\(.name) variant \(.inner.variant | variant($doc))" ),
          ( ($item.inner.struct.impls // $item.inner.enum.impls // [])
            | .[] | $doc.index[tostring]
            | select(.inner.impl.trait == null)
            | .inner.impl.items[] | $doc.index[tostring]
            | select(.visibility == "public")
            | if .inner.function then "\($path)::\(.name) fn \(sig(.))"
              else "\($path)::\(.name) \(.inner | keys[0])" end )
        end
    ] | unique | .[]' "$json")

if [[ "${1:-}" == "--update" ]]; then
  printf '%s\n' "$current" > "$snapshot"
  echo "updated $snapshot"
  exit 0
fi

if [[ ! -f "$snapshot" ]]; then
  echo "missing $snapshot: run $0 --update and commit it" >&2
  exit 1
fi

if ! diff -u "$snapshot" <(printf '%s\n' "$current"); then
  echo "shade-lib's public API changed; if deliberate, run $0 --update" >&2
  exit 1
fi
echo "shade-lib public API unchanged"
