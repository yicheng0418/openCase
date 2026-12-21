import json
import sys
from .graph import analyze, ProtocolError, MAX_BYTES
from .challenger import plan
from .history import analyze_history, MAX_BYTES as HISTORY_MAX_BYTES

def main():
    try:
        if sys.argv[1:] not in ([], ["challenge"], ["history"]):
            print("Usage: python -m opencase_ai [challenge|history]", file=sys.stderr)
            return 2
        operation = analyze_history if sys.argv[1:] == ["history"] else plan if sys.argv[1:] else analyze
        cap = HISTORY_MAX_BYTES if sys.argv[1:] == ["history"] else MAX_BYTES
        print(json.dumps(operation(sys.stdin.buffer.read(cap + 1)), ensure_ascii=False, sort_keys=True))
    except ProtocolError:
        print("Invalid or unavailable graph packet", file=sys.stderr)
        return 2
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
