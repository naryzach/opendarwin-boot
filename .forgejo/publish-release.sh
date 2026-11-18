#!/usr/bin/env bash
# Create (or reuse) the Forgejo release for a tag and upload files to it.
# Usage: publish-release.sh <tag> <title> <notes-file> <file>...
set -euo pipefail
tag=$1; title=$2; notes=$3; shift 3
auth=(-H "Authorization: token $FORGEJO_TOKEN")
json() { python3 -c "import json,sys
try:
    d = json.load(sys.stdin)
except Exception:
    d = None
$1"; }

id=$(curl -sS "${auth[@]}" "$FORGEJO_API/releases/tags/$tag" | json 'print(d["id"] if isinstance(d, dict) and "id" in d else "")')
if [ -z "$id" ]; then
  payload=$(python3 -c 'import json,sys; print(json.dumps({"tag_name": sys.argv[1], "name": sys.argv[2], "body": open(sys.argv[3]).read(), "draft": False, "prerelease": "-" in sys.argv[1]}))' "$tag" "$title" "$notes")
  id=$(curl -fsS "${auth[@]}" -H 'Content-Type: application/json' -d "$payload" "$FORGEJO_API/releases" | json 'print(d["id"])')
  echo "created release $tag (id $id)"
else
  echo "release $tag already exists (id $id): replacing matching assets"
fi

for f in "$@"; do
  [ -e "$f" ] || continue
  name=$(basename "$f")
  old=$(curl -fsS "${auth[@]}" "$FORGEJO_API/releases/$id/assets" | NAME="$name" json 'import os
print(next((str(a["id"]) for a in (d or []) if a["name"] == os.environ["NAME"]), ""))')
  [ -z "$old" ] || curl -fsS "${auth[@]}" -X DELETE "$FORGEJO_API/releases/$id/assets/$old"
  curl -fsS "${auth[@]}" -F "attachment=@$f" "$FORGEJO_API/releases/$id/assets?name=$name" >/dev/null
  echo "uploaded $name ($(du -h "$f" | cut -f1))"
done
