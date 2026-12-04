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

# Exercise the complete read-only path with a fake gh client. Auto-merge is
# disabled in this fixture, so the script must never call gh pr merge.
mkdir -p "$tmp_dir/bin"
cat > "$tmp_dir/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
case "${1:-}:${2:-}" in
  api:repos/*)
    printf '%s\n' '{"allow_auto_merge":false}'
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
    printf '%s\n' '[]'
    ;;
  pr:merge)
    echo 'unexpected auto-merge attempt' >&2
    exit 99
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
