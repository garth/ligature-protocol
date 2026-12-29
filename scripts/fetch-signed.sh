#!/bin/sh
# Downloads the signed packages of the commit that is checked out, and verifies
# them (#11, ADR 0048):
#
#   scripts/fetch-signed.sh DIR [PUBLIC_KEY]
#
# They are what the release workflow's dry run on main left for this commit.
# The devices are tried with them, and the tag's run fetches them again to
# publish them. The script ends with the command that makes the tag: its message
# carries the SHA-256 of SHA256SUMS, and check-tag.sh publishes only the files
# that match it. When a commit has more than one signed set the script names
# them and stops: delete the artifact of each that was not tried, on its run's
# page.
# DIR is made here. PUBLIC_KEY is for tests. Needs gh, and minisign or rsign.
set -eu

[ $# -ge 1 ] || { echo "usage: fetch-signed.sh DIR [PUBLIC_KEY]" >&2; exit 2; }
scripts=$(cd "$(dirname "$0")" && pwd)
dir=$1
[ ! -e "$dir" ] || { echo "fetch-signed.sh: $dir exists already" >&2; exit 1; }
version=$("$scripts/version.sh")
commit=$(git rev-parse HEAD)

runs=$(gh api --paginate \
    "repos/{owner}/{repo}/actions/workflows/release.yml/runs?event=workflow_dispatch&branch=main&status=success&head_sha=$commit" \
    --jq '.workflow_runs[].id')
sets=
for run in $runs; do
    names=$(gh api --paginate "repos/{owner}/{repo}/actions/runs/$run/artifacts" \
        --jq '.artifacts[] | select(.expired | not) | .name | select(startswith("signed-"))')
    for name in $names; do
        sets="$sets$run $name
"
    done
done
case $(printf '%s' "$sets" | wc -l | tr -d ' ') in
0)
    echo "fetch-signed.sh: no finished dry run on main has signed packages of $commit" >&2
    exit 1
    ;;
1) ;;
*)
    printf 'fetch-signed.sh: %s has more than one signed set; delete those that were not tried:\n%s' \
        "$commit" "$sets" >&2
    exit 1
    ;;
esac
run=${sets%% *}
name=${sets#* }
name=${name%?}
gh run download "$run" -n "$name" -D "$dir"
"$scripts/verify-release.sh" "$dir" "$version" ${2:+"$2"}
if command -v sha256sum >/dev/null 2>&1; then
    sum=$(sha256sum < "$dir/SHA256SUMS")
else
    sum=$(shasum -a 256 < "$dir/SHA256SUMS")
fi
cat <<EOT
commit $commit, run $run, artifact $name
Keep this command. It tags these files, once they have been tried:
  git tag -a v$version $commit -m "Ligature Protocol v$version" -m "SHA256SUMS: ${sum%% *}"
EOT
