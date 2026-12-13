#!/usr/bin/env bash
# 在同级目录补齐核心和设置仓库。已有检出只核对来源，保留分支与本地改动。
set -euo pipefail

if (( $# > 1 )) || [[ ${1:-} == -h || ${1:-} == --help ]]; then
    echo "用法：bash clone-workspace.sh [工作区父目录]"
    (( $# <= 1 )) && exit 0
    exit 2
fi

root=${1:-.}
if (( $# == 0 )) && [[ -f wind_input/Cargo.toml && -e .git ]]; then
    root=..
fi
mkdir -p -- "$root"
cd -- "$root"

for repo in WindInput wind-setting; do
    url="https://github.com/lizhuangs/$repo"
    if [[ ! -e $repo && ! -L $repo ]]; then
        git clone --branch main "$url.git" "$repo"
        continue
    fi
    if [[ ! -e $repo/.git ]] || ! origin=$(git -C "$repo" config --local --get remote.origin.url); then
        echo "$repo 已存在且无法确认仓库来源，已停止。" >&2
        exit 1
    fi
    case "${origin%.git}" in
        "$url"|"git@github.com:lizhuangs/$repo"|"ssh://git@github.com/lizhuangs/$repo")
            echo "保留现有 $repo，未切换分支或拉取更新。"
            ;;
        *)
            echo "$repo 的 origin 与 $url 不匹配，已停止。" >&2
            exit 1
            ;;
    esac
done
