#!/usr/bin/env bash
set -euo pipefail

# Render untrusted Git ref names as data. Never place them inside shell
# command-substitution delimiters or use them as a printf format string.
write_summary() {
  local summary_file="$1"
  local default_branch="$2"
  local branch_count="$3"
  local open_pr_count="$4"
  shift 4
  local -a untracked=("$@")

  {
    echo "### Safe branch integration audit"
    printf -- '- Default branch: %s\n' "$default_branch"
    printf -- '- Branches discovered: %s\n' "$branch_count"
    printf -- '- Open pull requests: %s\n' "$open_pr_count"
    printf -- '- Branches without an open PR: %s\n' "${#untracked[@]}"
    if (( ${#untracked[@]} > 0 )); then
      echo
      echo "#### Branches awaiting an explicit PR proposal"
      local branch
      for branch in "${untracked[@]}"; do
        printf -- '- %s\n' "$branch"
      done
    fi
  } >> "$summary_file"
}

main() {
  local gh_repo="${GH_REPO:?GH_REPO must be set}"
  local default_branch="${DEFAULT_BRANCH:?DEFAULT_BRANCH must be set}"
  local summary_file="${GITHUB_STEP_SUMMARY:?GITHUB_STEP_SUMMARY must be set}"
  local repo_json auto_merge_enabled branch_names prs_json open_pr_count pr_rows

  repo_json="$(gh api "repos/$gh_repo")"
  auto_merge_enabled="$(jq -r '.allow_auto_merge // false' <<<"$repo_json")"

  # Capture the paginated API result in this shell so failures are visible
  # under set -euo pipefail instead of being hidden by process substitution.
  branch_names="$(gh api --paginate "repos/$gh_repo/branches?per_page=100" --jq '.[].name')"
  local -a branches=()
  if [[ -n "$branch_names" ]]; then
    mapfile -t branches <<<"$branch_names"
  fi

  prs_json="$(gh pr list --repo "$gh_repo" --state open --limit 500 --json number,headRefName,baseRefName,isDraft)"
  open_pr_count="$(jq 'length' <<<"$prs_json")"

  local -a untracked=()
  local branch existing
  for branch in "${branches[@]}"; do
    [[ "$branch" == "$default_branch" ]] && continue
    existing="$(jq -r --arg b "$branch" '[.[] | select(.headRefName == $b)] | length' <<<"$prs_json")"
    if [[ "$existing" == "0" ]]; then
      untracked+=("$branch")
    fi
  done

  write_summary "$summary_file" "$default_branch" "${#branches[@]}" "$open_pr_count" "${untracked[@]}"

  if (( ${#untracked[@]} > 0 )); then
    echo "::notice::${#untracked[@]} branches have no open PR; this audit did not create PRs."
  fi

  # GitHub auto-merge must be enabled at repository level.
  if [[ "$auto_merge_enabled" != "true" ]]; then
    echo "::warning::Repository allow_auto_merge is false; no pull requests were merged."
    printf '%s\n' '- Auto-merge: disabled in repository settings; no merge attempted.' >> "$summary_file"
    return 0
  fi

  # Capture jq output before looping so malformed PR JSON fails the job.
  pr_rows="$(jq -r '.[] | [.number, .headRefName, .baseRefName, (.isDraft|tostring)] | @tsv' <<<"$prs_json")"
  while IFS=$'\t' read -r number head base draft; do
    [[ -z "${number:-}" || "$draft" == "true" || "$base" != "$default_branch" ]] && continue

    local checks count all_passed
    checks="$(gh pr checks "$number" --repo "$gh_repo" --json name,state)"
    count="$(jq 'length' <<<"$checks")"
    all_passed="$(jq 'length > 0 and all(.[]; .state == "SUCCESS")' <<<"$checks")"

    if [[ "$count" -gt 0 && "$all_passed" == "true" ]]; then
      echo "All reported checks passed for PR #$number; requesting GitHub auto-merge."
      gh pr merge "$number" --repo "$gh_repo" --merge --auto
      printf -- '- PR #%s (%s): all reported checks passed; auto-merge requested.\n' "$number" "$head" >> "$summary_file"
    else
      printf -- '- PR #%s (%s): left untouched (missing, pending or failing checks).\n' "$number" "$head" >> "$summary_file"
    fi
  done <<<"$pr_rows"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  main "$@"
fi
