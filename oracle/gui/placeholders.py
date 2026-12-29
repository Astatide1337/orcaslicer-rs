"""Compare the placeholder list of the G-code editor with the definitions compiled into the original."""
from pathlib import Path
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory() as folder:
    program = Path(folder) / 'placeholders'
    subprocess.run(['oracle/reference_program.sh', 'oracle/gui/placeholders.cpp', program], check=True)
    expected = subprocess.run([program], check=True, capture_output=True, text=True).stdout
table = Path('crates/gui/src/placeholders.tsv')
if '--write' in sys.argv:
    table.write_text(expected)
if table.read_text() != expected:
    sys.exit(f'{table} differs from reference')
print(expected.count('\n'), 'placeholder rows match')
