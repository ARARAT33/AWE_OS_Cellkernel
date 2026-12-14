#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/branch-integration-audit.sh
source "$script_dir/branch-integration-audit.sh"

tmp_dir="$(mktemp -d)"
trap 'rm -rf "$tmp_dir"' EXIT

# Reproduce the old failure mode: if a ref is placed between backticks in an
# echo string, Bash tries to execute a same-named command from the working dir.
mkdir -p "$tmp_dir/feat"
cat > "$tmp_dir/main" <<'COMMAND'
#!/usr/bin/env bash
printf 'executed\n' >> "$BRANCH_AUDIT_MARKER"
COMMAND
cat > "$tmp_dir/feat/marker" <<'COMMAND'
#!/usr/bin/env bash
printf 'executed\n' >> "$BRANCH_AUDIT_MARKER"
COMMAND
chmod +x "$tmp_dir/main" "$tmp_dir/feat/marker"

summary="$tmp_dir/summary.md"
marker="$tmp_dir/commands.log"
printf -v odd_branch 'feat/100%%\x60literal'
(
  cd "$tmp_dir"
  export BRANCH_AUDIT_MARKER="$marker"
  write_summary "$summary" "main" 3 1 "feat/marker" "$odd_branch"
)

if [[ -e "$marker" ]]; then
  echo "branch summary executed a ref name as a command" >&2
  exit 1
fi

grep -Fq -- '- Default branch: main' "$summary"
grep -Fq -- '- Branches discovered: 3' "$summary"
grep -Fq -- '- Open pull requests: 1' "$summary"
grep -Fq -- '- feat/marker' "$summary"
grep -Fq -- "- $odd_branch" "$summary"

empty_summary="$tmp_dir/empty-summary.md"
write_summary "$empty_summary" "main" 0 0
grep -Fq -- '- Branches without an open PR: 0' "$empty_summary"
if grep -Fq -- 'Branches awaiting an explicit PR proposal' "$empty_summary"; then
  echo "empty audit unexpectedly rendered an untracked-branches section" >&2
  exit 1
fi

# Exercise the production path with a fake gh client. The fake records any
# merge request so policy and TSV parsing can be tested without GitHub writes.
mkdir -p "$tmp_dir/bin"
cat > "$tmp_dir/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}:${2:-}" in
  api:repos/*)
    printf '{"allow_auto_merge":%s}\n' "${FAKE_AUTO_MERGE:-false}"
    ;;
  api:--paginate)
    if [[ "${FAKE_BRANCH_API_FAIL:-0}" == "1" ]]; then
      echo 'simulated branch API failure' >&2
      exit 42
    fi
    if [[ -n "${FAKE_BRANCHES:-}" ]]; then
      printf '%s' "$FAKE_BRANCHES"
    else
      printf 'main\nfeat/with-slash\n'
    fi
    ;;
  pr:list)
    printf '%s\n' "${FAKE_PRS:-[]}"
    ;;
  pr:checks)
    if [[ "${3:-}" == "7" ]]; then
      printf '%s\n' '[{"name":"quality","state":"SUCCESS"}]'
    else
      printf '%s\n' '[{"name":"quality","state":"PENDING"}]'
    fi
    ;;
  pr:merge)
    printf '%s\n' "$*" >> "${FAKE_GH_CALLS:?FAKE_GH_CALLS must be set}"
    ;;
  *)
    echo "unexpected gh invocation: $*" >&2
    exit 64
    ;;
esac
GH
chmod +x "$tmp_dir/bin/gh"

full_summary="$tmp_dir/full-summary.md"
GH_REPO='ARARAT33/AWE_OS_Cellkernel' \
DEFAULT_BRANCH='main' \
GITHUB_STEP_SUMMARY="$full_summary" \
FAKE_BRANCHES=$'main\nfeat/with-slash\n' \
PATH="$tmp_dir/bin:$PATH" \
bash "$script_dir/branch-integration-audit.sh" >/dev/null

grep -Fq -- '- Branches discovered: 2' "$full_summary"
grep -Fq -- '- Branches without an open PR: 1' "$full_summary"
grep -Fq -- '- feat/with-slash' "$full_summary"
grep -Fq -- 'Auto-merge: disabled in repository settings' "$full_summary"

# The merge path must split the tab-separated PR rows correctly, skip drafts
# and non-default-base PRs, and request auto-merge only for fully green checks.
merge_summary="$tmp_dir/merge-summary.md"
merge_calls="$tmp_dir/merge-calls.txt"
GH_REPO='ARARAT33/AWE_OS_Cellkernel' \
DEFAULT_BRANCH='main' \
GITHUB_STEP_SUMMARY="$merge_summary" \
FAKE_AUTO_MERGE=true \
FAKE_BRANCHES=$'main\n' \
FAKE_PRS='[{"number":7,"headRefName":"feat/ready","baseRefName":"main","isDraft":false},{"number":8,"headRefName":"feat/pending","baseRefName":"main","isDraft":false},{"number":9,"headRefName":"feat/draft","baseRefName":"main","isDraft":true},{"number":10,"headRefName":"feat/other-base","baseRefName":"dev","isDraft":false}]' \
FAKE_GH_CALLS="$merge_calls" \
PATH="$tmp_dir/bin:$PATH" \
bash "$script_dir/branch-integration-audit.sh" >/dev/null

grep -Fq -- 'pr merge 7 --repo ARARAT33/AWE_OS_Cellkernel --merge --auto' "$merge_calls"
if grep -Eq -- 'pr merge (8|9|10) ' "$merge_calls"; then
  echo "branch audit requested auto-merge for a non-green, draft or wrong-base PR" >&2
  exit 1
fi
grep -Fq -- 'PR #7 (feat/ready): all reported checks passed; auto-merge requested.' "$merge_summary"
grep -Fq -- 'PR #8 (feat/pending): left untouched' "$merge_summary"

# A paginated API failure must fail the job instead of silently producing a
# green/partial audit. The command substitution in main must preserve exit 42.
if GH_REPO='ARARAT33/AWE_OS_Cellkernel' \
  DEFAULT_BRANCH='main' \
  GITHUB_STEP_SUMMARY="$tmp_dir/failure-summary.md" \
  FAKE_BRANCH_API_FAIL=1 \
  PATH="$tmp_dir/bin:$PATH" \
  bash "$script_dir/branch-integration-audit.sh" >/dev/null 2>&1; then
  echo "branch API failure was incorrectly treated as success" >&2
  exit 1
fi

printf '%s\n' 'branch integration audit regression tests: PASS'
