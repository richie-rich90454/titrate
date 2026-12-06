"""Print the corpus files belonging to one shard.

Reads relative .tr paths on stdin (relative to tests/stdlib/src/tests) and
prints the ones whose harness path XOR-hashes into the requested shard.
The hash must match TITRATE_STDLIB_SHARD in trc/tests/stdlib_runtest.rs.

Usage: python3 scripts/shard_files.py 3/6 < file-list
"""

import sys

want, count = (int(part) for part in sys.argv[1].split("/"))
for rel in sys.stdin.read().split():
    path = "../tests/stdlib/src/tests/" + rel
    digest = 0
    for byte in path.encode():
        digest ^= byte
    if digest % count == want:
        print(rel)
