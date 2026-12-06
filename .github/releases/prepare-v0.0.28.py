import hashlib,json,subprocess,time
from pathlib import Path
ROOT=Path(__file__).resolve().parent
COMMIT='b902c0dbff5cd80e9f075f62335bc180688707c8'
REPO='aantoniadis/lenz'
# The tag push's build (47672778693) failed in its attach job (an unclosed quote in release.yml); the packages are
# rebuilt from the tag by one workflow_dispatch of the fixed release.yml on main.
BUILD_SOURCE_SHA='6a378cd835465bbc5d19431858fcd09e9250c765'
SUPERSEDED=[47672778693]
def api(path):
 return json.loads(subprocess.check_output(['gh','api',f'repos/{REPO}/{path}'],text=True))
for gate_attempt in range(120):
 try:
  gate=api('git/ref/heads/automation/validated-v0.0.28')
 except subprocess.CalledProcessError:
  print('Waiting for complete local CI',flush=True);time.sleep(30);continue
 assert gate['object']['sha']==COMMIT, gate
 break
else: raise RuntimeError('Local validation approval ref missing')
for attempt in range(120):
 runs=api(f'actions/workflows/release.yml/runs?head_sha={BUILD_SOURCE_SHA}&event=workflow_dispatch&per_page=20')['workflow_runs']
 if runs:
  assert len(runs)==1,[x['id'] for x in runs]
  run=runs[0]
  assert run['head_sha']==BUILD_SOURCE_SHA and run['head_branch']=='main'
  print('BUILD_STATUS',run['id'],run['status'],run['conclusion'],flush=True)
  if run['status']=='completed':
   assert run['conclusion']=='success',run['conclusion']
   break
 time.sleep(30)
else: raise RuntimeError('Native release builds did not finish in one hour')
r=next(release for release in api('releases?per_page=50') if release['tag_name']=='v0.0.28')
names={f'lenz-0.0.28-{t}.tar.gz{s}' for t in ['x86_64-unknown-linux-gnu','aarch64-unknown-linux-gnu','aarch64-apple-darwin'] for s in ['', '.sha256']}
names|={f'lenz-0.0.28-x86_64-pc-windows-msvc.zip{s}' for s in ['', '.sha256']}
assert len(r['assets'])==8 and {a['name'] for a in r['assets']}==names
assets={a['name']:a['digest'] for a in r['assets']}
assert all(isinstance(v,str) and v.startswith('sha256:') and len(v)==71 for v in assets.values())
expected=dict(commit=COMMIT,build_run=run['id'],release_id=r['id'],assets=assets,superseded_runs=SUPERSEDED,build_source=BUILD_SOURCE_SHA,notes_digest='sha256:'+hashlib.sha256((ROOT/'0.0.28.md').read_bytes()).hexdigest())
(ROOT/'0.0.28-manifest.json').write_text(json.dumps(expected,indent=2))
print('VERIFIED_MANIFEST',json.dumps(expected),flush=True)
