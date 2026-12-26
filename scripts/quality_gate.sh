#!/usr/bin/env bash
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

# 与 scripts/pre_commit_rust.sh 保持同步：这些纯秒级库 crate 已在 pre_commit_checks.sh
# 中跑过 `--lib`，这里不重复执行。
already_tested_in_precommit() {
  case "$1" in
    cccc-pair-contracts|cccc-pair-client|cccc-host-stats|cccc-system-proxy|cccc-linux-memory|cccc-windows-console|cccc-windows-process)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

# 包含真实子进程/长超时套件的重型 crate，默认在 `full` 模式与 CI 中全量运行。
is_heavy_process_crate() {
  case "$1" in
    cccc-pair-daemon|cccc-pair-runtime)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

collect_changed_files() {
  changed_files=()
  local file existing
  append_unique_file() {
    local candidate="$1"
    [[ -n "$candidate" ]] || return 0
    if [[ ${#changed_files[@]} -gt 0 ]]; then
      for existing in "${changed_files[@]}"; do
        [[ "$existing" == "$candidate" ]] && return 0
      done
    fi
    changed_files+=("$candidate")
  }

  while IFS= read -r file; do
    append_unique_file "$file"
  done < <(git diff --cached --name-only --diff-filter=ACMRD)
  if [[ ${#changed_files[@]} -eq 0 ]]; then
    while IFS= read -r file; do
      append_unique_file "$file"
    done < <(git diff --name-only --diff-filter=ACMRD)
    while IFS= read -r file; do
      append_unique_file "$file"
    done < <(git ls-files --others --exclude-standard)
  fi
}

run_fast_layered_tests() {
  collect_changed_files
  if [[ ${#changed_files[@]} -eq 0 ]]; then
    return 0
  fi

  local cores cargo_jobs
  cores="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
  cargo_jobs="${CCCC_CARGO_JOBS:-$((cores > 4 ? cores / 2 : 2))}"

  local clean_env=(env)
  local variable
  while IFS= read -r variable; do
    clean_env+=(-u "$variable")
  done < <(git rev-parse --local-env-vars)

  local needs_web_tests=0
  local fast_lib_packages=()
  local skipped_heavy_packages=()
  local file relative crate_dir manifest package_name existing found

  for file in "${changed_files[@]}"; do
    case "$file" in
      web/src/*)
        needs_web_tests=1
        ;;
      crates/*)
        relative="${file#crates/}"
        crate_dir="${relative%%/*}"
        manifest="crates/$crate_dir/Cargo.toml"
        if [[ -f "$manifest" ]]; then
          package_name="$(sed -n 's/^name = "\([^"]*\)"/\1/p' "$manifest" | head -n 1)"
          if [[ -n "$package_name" ]]; then
            if already_tested_in_precommit "$package_name"; then
              :
            elif is_heavy_process_crate "$package_name"; then
              found=0
              if [[ ${#skipped_heavy_packages[@]} -gt 0 ]]; then
                for existing in "${skipped_heavy_packages[@]}"; do
                  [[ "$existing" == "$package_name" ]] && found=1 && break
                done
              fi
              [[ "$found" == "0" ]] && skipped_heavy_packages+=("$package_name")
            else
              found=0
              if [[ ${#fast_lib_packages[@]} -gt 0 ]]; then
                for existing in "${fast_lib_packages[@]}"; do
                  [[ "$existing" == "$package_name" ]] && found=1 && break
                done
              fi
              [[ "$found" == "0" ]] && fast_lib_packages+=("$package_name")
            fi
          fi
        fi
        ;;
    esac
  done

  if [[ ${#fast_lib_packages[@]} -gt 0 ]]; then
    local pkg_args=()
    for package_name in "${fast_lib_packages[@]}"; do
      pkg_args+=(--package "$package_name")
    done
    local rust_started=$SECONDS
    echo "Running impacted Rust --lib unit tests: ${fast_lib_packages[*]}"
    "${clean_env[@]}" cargo test "${pkg_args[@]}" --lib --locked --jobs "$cargo_jobs"
    echo "✓ Impacted Rust --lib tests completed in $((SECONDS - rust_started))s"
    echo ""
  fi

  if [[ ${#skipped_heavy_packages[@]} -gt 0 ]]; then
    echo "ℹ Skipped heavy process/integration crates in fast mode (${skipped_heavy_packages[*]}); run targeted \`cargo test -p <pkg> --lib -- <filter>\` or \`scripts/quality_gate.sh full\`."
    echo ""
  fi

  if [[ "$needs_web_tests" == "1" ]]; then
    local web_started=$SECONDS
    echo "Running impacted web tests (npm -C web run test:changed)..."
    npm -C web run test:changed
    echo "✓ Impacted web tests completed in $((SECONDS - web_started))s"
    echo ""
  fi
}

mode="${1:-fast}"
case "$mode" in
  fast)
    gate_started=$SECONDS
    uvx ruff check scripts tests
    scripts/pre_commit_checks.sh
    run_fast_layered_tests
    echo "Fast quality gate completed in $((SECONDS - gate_started))s."
    ;;
  full)
    uvx ruff check scripts tests
    scripts/pre_commit_checks.sh --full
    ;;
  *)
    echo "usage: scripts/quality_gate.sh [fast|full]" >&2
    exit 2
    ;;
esac
