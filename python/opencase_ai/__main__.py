import json
import sys
from .graph import analyze, ProtocolError, MAX_BYTES
from .challenger import plan

def main():
    try:
        if sys.argv[1:] not in ([], ["challenge"]):
            print("Usage: python -m opencase_ai [challenge]", file=sys.stderr)
            return 2
        operation = plan if sys.argv[1:] else analyze
        print(json.dumps(operation(sys.stdin.buffer.read(MAX_BYTES + 1)), ensure_ascii=False, sort_keys=True))
    except ProtocolError:
        print("Invalid or unavailable graph packet", file=sys.stderr)
        return 2
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
