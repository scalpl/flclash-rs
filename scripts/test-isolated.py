"""Run every Rust test once in a fresh process; no retries or ignored failures."""
from pathlib import Path
from datetime import datetime
import json
import os
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
os.chdir(root)
env = os.environ.copy()
env.update(CARGO_PROFILE_DEV_DEBUG='1', CARGO_PROFILE_TEST_DEBUG='1', CARGO_INCREMENTAL='0')
build = subprocess.run(['cargo', 'test', '--offline', '--locked', '--no-run', '--message-format=json'],
                       env=env, capture_output=True, text=True, encoding='utf-8', errors='replace')
folder = root / '.dev' / 'isolated-test-results' / f'{datetime.now():%Y%m%d-%H%M%S}-{os.getpid()}'
folder.mkdir(parents=True, exist_ok=True)
(folder / 'build.log').write_text(build.stdout + build.stderr, encoding='utf-8')
if build.returncode:
    print(f'Build failed; see {folder / "build.log"}')
    sys.exit(build.returncode)
executables = []
for line in build.stdout.splitlines():
    try:
        value = json.loads(line)
    except ValueError:
        continue
    if value.get('reason') == 'compiler-artifact' and value.get('profile', {}).get('test') and value.get('executable'):
        executables.append(value['executable'])
if not executables:
    raise RuntimeError('No test executable found')
results = []
for executable in executables:
    listed = subprocess.run([executable, '--list'], env=env, capture_output=True, text=True, encoding='utf-8', check=True)
    names = [line[:-6] for line in listed.stdout.splitlines() if line.endswith(': test')]
    for name in names:
        number = len(results) + 1
        process = subprocess.Popen([executable, name, '--exact', '--include-ignored', '--test-threads=1'],
                                   env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                   text=True, encoding='utf-8', errors='replace',
                                   start_new_session=(os.name != 'nt'))
        try:
            stdout, stderr = process.communicate(timeout=120)
            output = stdout + stderr
            code = process.returncode
        except subprocess.TimeoutExpired:
            # Stop only this owned test process tree, including its test core.
            if os.name == 'nt':
                stopped = subprocess.run(['taskkill', '/PID', str(process.pid), '/T', '/F'], capture_output=True)
                if stopped.returncode and process.poll() is None:
                    raise RuntimeError('Could not stop owned timed-out test tree')
            else:
                import signal
                os.killpg(process.pid, signal.SIGKILL)
            stdout, stderr = process.communicate()
            output, code = stdout + stderr + '\nTest exceeded the 120 second per-process deadline', 124
        (folder / f'{number:03d}.log').write_text(output, encoding='utf-8')
        results.append({'test': name, 'exit': code, 'log': f'{number:03d}.log'})
        (folder / 'results.json').write_text(json.dumps(results, indent=2), encoding='utf-8')
        print(f'{number}: {"PASS" if code == 0 else "FAIL"} {name}', flush=True)
failed = [result for result in results if result['exit'] != 0]
print(f'Total {len(results)}, passed {len(results)-len(failed)}, failed {len(failed)}')
print(f'Logs: {folder}')
sys.exit(bool(failed))
