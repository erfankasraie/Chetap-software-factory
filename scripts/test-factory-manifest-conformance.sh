#!/usr/bin/env bash
set -euo pipefail

schema="schemas/chetap-factory-manifest-v1.schema.json"
command -v check-jsonschema >/dev/null 2>&1 || {
  echo "check-jsonschema is required. Install with: python -m pip install check-jsonschema==0.31.3" >&2
  exit 2
}
[[ -f "$schema" ]] || {
  echo "Missing schema: $schema" >&2
  exit 2
}

mapfile -t valid_files < <(
  find examples tests/conformance/valid -type f -name '*.yaml' -print | sort
)
mapfile -t invalid_files < <(
  find tests/conformance/invalid -type f -name '*.yaml' -print | sort
)

(("${#valid_files[@]}" > 0)) || {
  echo "No positive conformance fixtures found." >&2
  exit 1
}
(("${#invalid_files[@]}" > 0)) || {
  echo "No negative conformance fixtures found." >&2
  exit 1
}

for file in "${valid_files[@]}"; do
  echo "VALID  $file"
  check-jsonschema --schemafile "$schema" "$file"
done

for file in "${invalid_files[@]}"; do
  echo "INVALID $file (must be rejected)"
  if check-jsonschema --schemafile "$schema" "$file"; then
    echo "Expected schema rejection, but the document was accepted: $file" >&2
    exit 1
  fi
done

echo "Factory Manifest v1 schema conformance passed."
