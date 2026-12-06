import json
import subprocess
import tomllib
from pathlib import Path


def load_toml(path):
    with Path(path).open("rb") as file:
        return tomllib.load(file)


metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1"]
))
version = json.loads(Path(".github/release-please/manifest.json").read_text())["."]
workspace = {p["name"]: p for p in metadata["packages"] if p["id"] in metadata["workspace_members"]}
local = [p for p in load_toml("Cargo.lock")["package"] if "source" not in p]
if sorted(p["name"] for p in local) != sorted(workspace):
    raise SystemExit("The release version selector must match exactly the workspace members")
if load_toml("Cargo.toml")["workspace"]["package"]["version"] != version:
    raise SystemExit("The release manifest must match the Cargo workspace version")
for package in local:
    member = workspace[package["name"]]
    if load_toml(member["manifest_path"])["package"]["version"] != {"workspace": True}:
        raise SystemExit(f"{member['name']} must inherit the workspace version")
    if member["version"] != version or package["version"] != version:
        raise SystemExit(f"{member['name']} must match release version {version}")
