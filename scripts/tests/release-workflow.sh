#!/usr/bin/env bash
# Takes the run block of one step of the Release workflow out of .github/workflows/release.yml as the file holds it and
# runs it under bash -e against a throwaway tree, with the event's values in its environment and a GITHUB_OUTPUT file of
# its own. The cases pin the refusals of the release arm of the guard's step, which no run short of a release reaches,
# and the changelog section check of its other arm, which no run over the real tree can fail, since the real changelog
# holds the version's section. The cases of the version's form run versions other than the one that the real tree holds,
# each on a tree with its own section, so the pattern alone decides. The archive check of the job publish runs with each
# archive of the binary job's matrix missing in turn and then with each present, since no run short of a release reaches
# that job. The step that writes the image's tags runs with the stand-ins for docker and gh under
# scripts/tests/release-workflow-bin, which answer from a fake registry and from files of invented answers, so the step
# reaches neither the registry nor GitHub. A step is selected by its id or by a text of its block, so no step needs an
# id for a case. Each block is read through the yaml module of python3 and through yq where the host holds both, and a
# block whose two texts differ ends the script, so such a run proves both readers. A host or a runner image that holds
# one of the two reads through that one, and the script's last line names each reader that read. yq is the tool of
# github.com/mikefarah/yq here, and a jq wrapper of that name counts as none.
set -euo pipefail

here=$(cd "$(dirname "$0")/../.." && pwd)
workflow="$here/.github/workflows/release.yml"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL $1" >&2; exit 1; }

# The readers that this host holds, in the order in which the last line names them.
readers=()
if python3 -I -c 'import yaml' 2> /dev/null; then readers+=("python3 yaml"); fi
# The yq arm speaks the dialect of github.com/mikefarah/yq. A jq wrapper of the same name, such as the one that Debian's
# package installs, has no strenv, so it reads nothing here.
if command -v yq > /dev/null && [ "$(probe=ok yq -n 'strenv(probe)' 2> /dev/null)" = ok ]; then readers+=(yq); fi
[ "${#readers[@]}" -gt 0 ] || fail "neither the yaml module of python3 nor yq reads the workflow"

# Runs one read of the workflow through each reader of the host and prints its text. Fails where two readers print
# different texts, so a filter of one reader that selects another value ends the script on a host that holds both.
both() {
  local what=$1 module_arm=$2 yq_arm=$3 reader text first
  shift 3
  for reader in "${readers[@]}"; do
    case $reader in
      yq) text=$("$yq_arm" "$@") || exit 1 ;;
      *) text=$("$module_arm" "$@") || exit 1 ;;
    esac
    if [ "$reader" = "${readers[0]}" ]; then
      first=$text
    elif [ "$text" != "$first" ]; then
      fail "the readers differ on $what"
    fi
  done
  printf '%s\n' "$first"
}

block_module() {
  python3 -I - "$workflow" "$1" "$2" <<'PY'
import sys

import yaml

file, job, step = sys.argv[1:4]
with open(file, encoding="utf-8") as handle:
    steps = yaml.safe_load(handle)["jobs"][job]["steps"]
if step.startswith("~"):
    blocks = [entry["run"] for entry in steps if step[1:] in entry.get("run", "")]
else:
    blocks = [entry["run"] for entry in steps if entry.get("id") == step and "run" in entry]
if len(blocks) != 1:
    sys.exit(f"{file}: the job {job} holds {len(blocks)} run blocks for {step}")
sys.stdout.write(blocks[0])
PY
}

# The values reach yq through the environment, so no text of a selector is read as part of the expression. A step with
# no run is left out ahead of contains, since the manual does not say what contains answers for a null.
block_yq() {
  local job=$1 step=$2 filter count
  if [[ $step == "~"* ]]; then
    filter='select(has("run")) | select(.run | contains(strenv(text)))'
  else
    filter='select(has("run") and .id == strenv(step))'
  fi
  count=$(job=$job step=$step text=${step:1} yq "[.jobs[strenv(job)].steps[] | $filter] | length" "$workflow")
  [ "$count" = 1 ] || fail "$workflow: the job $job holds $count run blocks for $step"
  job=$job step=$step text=${step:1} yq ".jobs[strenv(job)].steps[] | $filter | .run" "$workflow"
}

# Prints the run block of one step of a job. The selector is the step's id, or ~<text> for the one run block of the
# job that holds the text. Fails where the job holds no such block or more than one.
block() { both "the run block $2 of the job $1" block_module block_yq "$@"; }

matrix_module() {
  python3 -I - "$workflow" <<'PY'
import sys

import yaml

with open(sys.argv[1], encoding="utf-8") as handle:
    entries = yaml.safe_load(handle)["jobs"]["binary"]["strategy"]["matrix"]["include"]
for entry in entries:
    print(f'{entry["target"]}.{entry["archive"]}')
PY
}

matrix_yq() { yq '.jobs.binary.strategy.matrix.include[] | .target + "." + .archive' "$workflow"; }

# Prints one line "<target>.<archive>" per entry of the matrix of the job binary, in the matrix's order: the ending of
# the archive that the entry's leg uploads.
archive_endings() { both "the matrix of the job binary" matrix_module matrix_yq; }

# Makes a throwaway tree and prints its path: a Cargo.toml whose [package] states the version, and a
# docs/site/changelog.md with one line "## <heading>" per heading.
new_tree() {
  local tree heading
  tree=$(mktemp -d "$tmp/tree.XXXXXX")
  printf '[package]\nname = "phoebis-proxy"\nversion = "%s"\n' "$1" > "$tree/Cargo.toml"
  shift
  mkdir -p "$tree/docs/site"
  : > "$tree/docs/site/changelog.md"
  for heading in "$@"; do
    echo "## $heading" >> "$tree/docs/site/changelog.md"
  done
  echo "$tree"
}

# Runs a block file under bash -e inside a tree. GITHUB_OUTPUT is the emptied file $tmp/output, GITHUB_REPOSITORY an
# invented name, and each NAME=value joins the environment. Sets $status to the block's own status. The block's own
# lines go to $tmp/block.log, which expect_status prints where the status differs.
run_block() {
  local file=$1 tree=$2
  shift 2
  : > "$tmp/output"
  status=0
  env -C "$tree" GITHUB_OUTPUT="$tmp/output" GITHUB_REPOSITORY=Example-Owner/example "$@" bash -e "$file" \
    > "$tmp/block.log" 2>&1 || status=$?
}

# FAIL <case> where $status differs.
expect_status() {
  if [ "$status" != "$2" ]; then
    cat "$tmp/block.log" >&2
    fail "$1 ended with status $status"
  fi
}

# FAIL <case> where $tmp/output holds no line equal to <line>.
expect_output() {
  grep -Fqx -- "$2" "$tmp/output" || fail "$1 wrote no line $2"
}

# FAIL <case> where the block printed no line equal to <line>.
expect_line() {
  if ! grep -Fqx -- "$2" "$tmp/block.log"; then
    cat "$tmp/block.log" >&2
    fail "$1 printed no line $2"
  fi
}

# A case of the job publish runs on these invented values: the run's two members, two members of another build of the
# same version, the case's commit, and the tags that the meta step gives 0.1.0, which hold no major-only tag for a 0.x
# version.
bin="$here/scripts/tests/release-workflow-bin"
image=ghcr.io/example-owner/example
run_amd64=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
run_arm64=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
other_amd64=cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
other_arm64=dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd
commit=0123456789abcdef0123456789abcdef01234567
tags="$image:0.1.0
$image:0.1
$image:latest
$image:sha-0a1b2c3"

# Makes the directory of one case of the job publish and prints its path: digests/ with one empty file per member of
# the run's list, named by the member's hex digest, registry/ in the layout that the stand-in for docker reads, with
# the two members and no tag, and assets/, which is empty. It also writes github/release.json as
# {"draft":false,"prerelease":false,"tag_name":"0.1.0"} and github/tag.json as {"sha":"<the case's commit>"}.
new_publish_case() {
  local dir
  dir=$(mktemp -d "$tmp/publish.XXXXXX")
  mkdir -p "$dir/assets" "$dir/digests" "$dir/github" "$dir/registry/members" "$dir/registry/tags"
  touch "$dir/digests/$run_amd64" "$dir/digests/$run_arm64"
  printf '{"architecture":"amd64","os":"linux"}\n' > "$dir/registry/members/$run_amd64"
  printf '{"architecture":"arm64","os":"linux"}\n' > "$dir/registry/members/$run_arm64"
  printf '{"draft":false,"prerelease":false,"tag_name":"0.1.0"}\n' > "$dir/github/release.json"
  printf '{"sha":"%s"}\n' "$commit" > "$dir/github/tag.json"
  echo "$dir"
}

# Copies registry/tags to tags.before, then runs the block of the step that writes the tags inside <case-dir>/digests
# through run_block, with the stand-ins' directory in front of PATH, RUNNER_TEMP=<case-dir>,
# FAKE_REGISTRY=<case-dir>/registry, an invented IMAGE, VERSION=0.1.0 and the TAGS of that version. It also sets
# FAKE_GITHUB=<case-dir>/github, GH_TOKEN to an invented value, RELEASE_ID=1, EVENT_PRERELEASE=false and GITHUB_SHA to
# the case's commit. A NAME=value of the caller replaces the helper's, since env keeps the last value of a name.
# Ends with FAIL ahead of the block where a stand-in of scripts/tests/release-workflow-bin is missing or not executable,
# since the shell's search skips a file with no execute bit and the block would then call another tool of that name.
run_tag_step() {
  local dir=$1 name
  shift
  for name in docker gh; do
    [ -x "$here/scripts/tests/release-workflow-bin/$name" ] \
      || fail "the stand-in for $name is missing or not executable"
  done
  block publish '~imagetools create' > "$tmp/tags.sh"
  cp -R "$dir/registry/tags" "$dir/tags.before"
  run_block "$tmp/tags.sh" "$dir/digests" PATH="$bin:$PATH" RUNNER_TEMP="$dir" FAKE_REGISTRY="$dir/registry" \
    IMAGE="$image" VERSION=0.1.0 TAGS="$tags" FAKE_GITHUB="$dir/github" GH_TOKEN=invented-token RELEASE_ID=1 \
    EVENT_PRERELEASE=false GITHUB_SHA="$commit" "$@"
}

# FAIL <case> where registry/tags differs from tags.before.
expect_tags_unmoved() {
  diff -r "$2/tags.before" "$2/registry/tags" > /dev/null || fail "$1 changed the tags of the registry"
}

# FAIL <case> where a tag of TAGS has no file with the run's two members.
expect_tags_written() {
  local tag members
  while IFS= read -r tag; do
    members=$(jq -c '[.manifests[].digest] | sort' "$2/registry/tags/${tag##*:}" 2> /dev/null) || members=
    [ "$members" = "[\"sha256:$run_amd64\",\"sha256:$run_arm64\"]" ] || fail "$1 wrote no tag $tag on the run's list"
  done <<< "$tags"
}

block guard decide > "$tmp/decide.sh"

# The tree holds the tag's section, so the compare with the version alone refuses the tag.
tree=$(new_tree 0.1.0 0.1.0 0.2.0)
run_block "$tmp/decide.sh" "$tree" EVENT=release TAG=0.2.0 PRERELEASE=false
expect_status "a release whose tag differs from the package version" 1

tree=$(new_tree 0.1.0 0.0.9)
run_block "$tmp/decide.sh" "$tree" EVENT=release TAG=0.1.0 PRERELEASE=false
expect_status "a release whose tag has no changelog section" 1

tree=$(new_tree 0.1.0 0.1.0)
run_block "$tmp/decide.sh" "$tree" EVENT=release TAG=0.1.0 PRERELEASE=
expect_status "a release whose event states no prerelease mark" 1

# Each arm of the mark's compare refuses the mark that disagrees with the tag's suffix and passes the one that agrees.
plain=$(new_tree 0.1.0 0.1.0)
suffixed=$(new_tree 0.1.0-rc.1 0.1.0-rc.1)
run_block "$tmp/decide.sh" "$plain" EVENT=release TAG=0.1.0 PRERELEASE=true
expect_status "a release of 0.1.0 marked as a prerelease" 1
run_block "$tmp/decide.sh" "$suffixed" EVENT=release TAG=0.1.0-rc.1 PRERELEASE=false
expect_status "a release of 0.1.0-rc.1 not marked as a prerelease" 1
run_block "$tmp/decide.sh" "$plain" EVENT=release TAG=0.1.0 PRERELEASE=false
expect_status "a release of 0.1.0 not marked as a prerelease" 0
expect_output "a release of 0.1.0 not marked as a prerelease" push=true
run_block "$tmp/decide.sh" "$suffixed" EVENT=release TAG=0.1.0-rc.1 PRERELEASE=true
expect_status "a release of 0.1.0-rc.1 marked as a prerelease" 0
expect_output "a release of 0.1.0-rc.1 marked as a prerelease" push=true

tree=$(new_tree 0.1.0 0.0.9)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch whose version has no changelog section" 1
tree=$(new_tree 0.1.0 0.1.0)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch whose version has its changelog section" 0
expect_output "a dispatch whose version has its changelog section" push=false

tree=$(new_tree 0.1.0)
printf '# Changelog\r\n\r\n## 0.1.0\r\n\r\n- One entry.\r\n' > "$tree/docs/site/changelog.md"
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch TAG= PRERELEASE=
expect_status "a dispatch over a changelog with CRLF line endings" 0

# The guard reads the manifest by lines, as it reads the changelog, so a carriage return at a line's end is no part of
# the version.
tree=$(new_tree 0.1.0 0.1.0)
printf '[package]\r\nname = "phoebis-proxy"\r\nversion = "0.1.0"\r\n' > "$tree/Cargo.toml"
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch over a Cargo.toml with CRLF line endings" 0
expect_output "a dispatch over a Cargo.toml with CRLF line endings" version=0.1.0

# Each tree holds its version's section, so the form alone decides.
tree=$(new_tree 01.2.3 01.2.3)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 01.2.3" 1
tree=$(new_tree 0.1.0-rc.01 0.1.0-rc.01)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-rc.01" 1
tree=$(new_tree 0.1.0-rc..1 0.1.0-rc..1)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-rc..1" 1
tree=$(new_tree 0a1.0 0a1.0)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0a1.0" 1
tree=$(new_tree 0.1a0 0.1a0)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1a0" 1
tree=$(new_tree 0.1.0-rc+1 0.1.0-rc+1)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-rc+1" 1
tree=$(new_tree 0.1.0rc1 0.1.0rc1)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0rc1" 1
tree=$(new_tree 0.1.0-rc-1 0.1.0-rc-1)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-rc-1" 0
tree=$(new_tree 0.1.0-1-rc 0.1.0-1-rc)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-1-rc" 0
tree=$(new_tree 1.0.0-rc.1.2 1.0.0-rc.1.2)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 1.0.0-rc.1.2" 0
tree=$(new_tree 1.0.0-a 1.0.0-a)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 1.0.0-a" 0
tree=$(new_tree 0.100.0 0.100.0)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.100.0" 0
tree=$(new_tree 0.1.0-10a 0.1.0-10a)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-10a" 0
tree=$(new_tree 0.1.0-RC 0.1.0-RC)
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of 0.1.0-RC" 0

# The bound is 128 bytes: the six of "0.1.0-", three times the forty letters and two more make 128, and one more 129.
letters=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
at_bound="0.1.0-$letters$letters${letters}aa"
past_bound="${at_bound}a"
tree=$(new_tree "$past_bound" "$past_bound")
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of a version of 129 bytes" 1
expect_line "a dispatch of a version of 129 bytes" \
  "Cargo.toml states a version of more than 128 bytes, which an image tag cannot hold"
tree=$(new_tree "$at_bound" "$at_bound")
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of a version of 128 bytes" 0
# A version that is past the bound and not of the form gets the form's message, as a malformed version of each length
# does.
tree=$(new_tree "$at_bound+" "$at_bound+")
run_block "$tmp/decide.sh" "$tree" EVENT=workflow_dispatch
expect_status "a dispatch of a version of 129 bytes that is not of the form" 1
expect_line "a dispatch of a version of 129 bytes that is not of the form" \
  "Cargo.toml states a package version that is not X.Y.Z or X.Y.Z-suffix"

# The matrix of the job binary names the targets, and the check's loop names them a second time, since a job cannot read
# the matrix of another job. With each archive of the matrix left out in turn the check ends with status 1, and with
# each present it ends with 0, so a target that stands in one of the two lists alone fails here.
block publish '~is missing' > "$tmp/archives.sh"
text=$(archive_endings)
mapfile -t endings <<< "$text"

# Makes a runner's directory whose assets/ holds each archive of the matrix but the one that the argument names, and
# prints its path.
new_assets() {
  local dir ending
  dir=$(mktemp -d "$tmp/runner.XXXXXX")
  mkdir "$dir/assets"
  for ending in "${endings[@]}"; do
    [ "$ending" = "$1" ] || touch "$dir/assets/phoebis-proxy-0.1.0-$ending"
  done
  echo "$dir"
}

for left_out in "${endings[@]}"; do
  runner=$(new_assets "$left_out")
  run_block "$tmp/archives.sh" "$runner" RUNNER_TEMP="$runner" VERSION=0.1.0
  expect_status "a publish whose assets lack the archive $left_out" 1
done
runner=$(new_assets "")
run_block "$tmp/archives.sh" "$runner" RUNNER_TEMP="$runner" VERSION=0.1.0
expect_status "a publish whose assets hold each archive of the matrix" 0

# The version's tag names two other digests ahead of the run, written with the fake's own create.
dir=$(new_publish_case)
printf '{"architecture":"amd64","os":"linux"}\n' > "$dir/registry/members/$other_amd64"
printf '{"architecture":"arm64","os":"linux"}\n' > "$dir/registry/members/$other_arm64"
FAKE_REGISTRY="$dir/registry" "$bin/docker" buildx imagetools create -t "$image:0.1.0" \
  "$image@sha256:$other_amd64" "$image@sha256:$other_arm64"
run_tag_step "$dir"
expect_status "a publish whose version tag names two other digests" 1
expect_tags_unmoved "a publish whose version tag names two other digests" "$dir"

# A first release finds no version tag, and a second run of the failed jobs alone finds the tag on its own digests.
# Both write the tags.
dir=$(new_publish_case)
run_tag_step "$dir"
expect_status "a publish with no version tag" 0
expect_tags_written "a publish with no version tag" "$dir"
dir=$(new_publish_case)
FAKE_REGISTRY="$dir/registry" "$bin/docker" buildx imagetools create -t "$image:0.1.0" \
  "$image@sha256:$run_amd64" "$image@sha256:$run_arm64"
run_tag_step "$dir"
expect_status "a publish whose version tag names the run's own digests" 0
expect_tags_written "a publish whose version tag names the run's own digests" "$dir"

# A read that fails tells nothing of the tag, so a block that took it for an absent tag would move the version's tag
# off the two other digests.
dir=$(new_publish_case)
printf '{"architecture":"amd64","os":"linux"}\n' > "$dir/registry/members/$other_amd64"
printf '{"architecture":"arm64","os":"linux"}\n' > "$dir/registry/members/$other_arm64"
FAKE_REGISTRY="$dir/registry" "$bin/docker" buildx imagetools create -t "$image:0.1.0" \
  "$image@sha256:$other_amd64" "$image@sha256:$other_arm64"
touch "$dir/registry/fail-read"
run_tag_step "$dir"
expect_status "a publish whose registry fails the read of the version tag" 1
expect_tags_unmoved "a publish whose registry fails the read of the version tag" "$dir"

# The case "a publish with no version tag" above holds each answer as published. Each case below, but the one where the
# release and the event both carry the prerelease mark, changes one answer of the release or of its tag, so its own stop
# alone can end the step.
dir=$(new_publish_case)
rm "$dir/github/release.json"
run_tag_step "$dir"
expect_status "a publish whose release is gone" 1
expect_tags_unmoved "a publish whose release is gone" "$dir"
dir=$(new_publish_case)
printf '{"draft":true,"prerelease":false,"tag_name":"0.1.0"}\n' > "$dir/github/release.json"
run_tag_step "$dir"
expect_status "a publish whose release is a draft" 1
expect_tags_unmoved "a publish whose release is a draft" "$dir"
dir=$(new_publish_case)
printf '{"draft":false,"prerelease":false,"tag_name":"0.1.1"}\n' > "$dir/github/release.json"
run_tag_step "$dir"
expect_status "a publish whose release names another tag" 1
expect_tags_unmoved "a publish whose release names another tag" "$dir"
dir=$(new_publish_case)
printf '{"draft":false,"prerelease":true,"tag_name":"0.1.0"}\n' > "$dir/github/release.json"
run_tag_step "$dir"
expect_status "a publish whose release is marked as a prerelease" 1
expect_tags_unmoved "a publish whose release is marked as a prerelease" "$dir"
# The event's mark is the one that the release must keep, and the block reads no suffix, so a release that was published
# as a prerelease gets its tags.
dir=$(new_publish_case)
printf '{"draft":false,"prerelease":true,"tag_name":"0.1.0"}\n' > "$dir/github/release.json"
run_tag_step "$dir" EVENT_PRERELEASE=true
expect_status "a publish whose release and event both carry the prerelease mark" 0
expect_tags_written "a publish whose release and event both carry the prerelease mark" "$dir"
dir=$(new_publish_case)
printf '{"sha":"fedcba9876543210fedcba9876543210fedcba98"}\n' > "$dir/github/tag.json"
run_tag_step "$dir"
expect_status "a publish whose release tag names another commit" 1
expect_tags_unmoved "a publish whose release tag names another commit" "$dir"
dir=$(new_publish_case)
rm "$dir/github/tag.json"
run_tag_step "$dir"
expect_status "a publish whose release tag is gone" 1
expect_tags_unmoved "a publish whose release tag is gone" "$dir"

# The line names each reader that read, so a log shows whether a run compared the two.
names=${readers[0]}
[ "${#readers[@]}" -eq 1 ] || names="$names and ${readers[1]}"
echo "release-workflow: ok ($names)"
