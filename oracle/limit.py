"""Import this first in a script that starts many slicers: they share a limit of memory, and a runaway one dies alone.

Without it the system may kill everything that belongs to the same session. ORCA_MEMORY changes the limit."""
import os, shutil, subprocess, sys

SLICE = 'orca-tests.slice'
if not os.environ.get('ORCA_LIMITED') and shutil.which('systemd-run'):
    limit = os.environ.get('ORCA_MEMORY', '12G')
    properties = [f'MemoryMax={limit}', 'MemorySwapMax=0']
    try: done = subprocess.run(['systemctl', '--user', 'set-property', '--runtime', SLICE, *properties], capture_output=True, timeout=10).returncode == 0
    except (OSError, subprocess.TimeoutExpired): done = False
    # Machines without a user session, such as those of the CI, go on without a limit.
    if done:
        os.environ['ORCA_LIMITED'] = '1'; sys.stdout.flush()
        os.execvp('systemd-run', ['systemd-run', '--user', '--scope', '--quiet', '--collect', f'--slice={SLICE}', '-p', 'OOMPolicy=continue', sys.executable, *sys.orig_argv[1:]])
