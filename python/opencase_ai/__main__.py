import json
import sys
from .graph import analyze, ProtocolError, MAX_BYTES

def main():
    try:
        print(json.dumps(analyze(sys.stdin.buffer.read(MAX_BYTES + 1)), ensure_ascii=False, sort_keys=True))
    except ProtocolError:
        print("Invalid or unavailable graph packet", file=sys.stderr)
        return 2
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
