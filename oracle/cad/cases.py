"""Extract the ordered upstream inventory used by the Rust replay tables."""
import re
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_text()
for i, match in enumerate(re.finditer(r'^TEST_CASE\(\s*"([^"]+)"', source, re.M), 1):
    print(i, match[1], sep='\t')
