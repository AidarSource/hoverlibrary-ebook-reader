from pathlib import Path
import yaml

root = Path(__file__).resolve().parents[1]
workflow = yaml.load((root / ".github/workflows/release.yml").read_text(), Loader=yaml.BaseLoader)
events = workflow["on"]
assert events["push"] == {"branches": ["master"], "tags": ["v*"]}
assert events["pull_request"] == {"branches": ["master"]}
assert "workflow_dispatch" in events
jobs = workflow["jobs"]
for platform in ("windows", "macos", "linux"):
    assert "if" not in jobs[platform] and "needs" not in jobs[platform]
    assert platform in jobs["publish"]["needs"]
    assert any(step.get("uses", "").startswith("actions/upload-artifact@") for step in jobs[platform]["steps"])
assert jobs["windows"]["runs-on"].startswith("windows-")
assert jobs["linux"]["runs-on"].startswith("ubuntu-")
assert jobs["macos"]["runs-on"] == "${{ matrix.os }}"
runners = jobs["macos"]["strategy"]["matrix"]["include"]
assert any(job["os"].endswith("-intel") for job in runners)
assert any(job["os"].startswith("macos-") and not job["os"].endswith("-intel") for job in runners)
assert workflow["permissions"] == {"contents": "read"}
assert all("permissions" not in job for name, job in jobs.items() if name != "publish")
gate = jobs["publish"]["if"].split(" && ")
assert "github.event_name == 'push'" in gate
assert "github.ref_type == 'tag'" in gate
assert "startsWith(github.ref_name, 'v')" in gate
assert "needs.windows.result == 'success'" in gate
print("Shared branch, native build jobs and release conditions passed.")
