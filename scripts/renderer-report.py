"""Read a signal followed by sanitized module names from stdin."""
import sys


def classify(signal: str, frames: list[str]) -> str:
    if signal == "SIGSEGV" and any(f.startswith("libnvidia-eglcore.") for f in frames):
        return "egl-frame"
    if signal == "SIGABRT" and any(f.startswith("libwebkit2gtk") for f in frames):
        return "webkit-abort"
    return "unknown"


if __name__ == "__main__":
    fields = sys.stdin.read(16384).split()
    print(classify(fields[0], fields[1:]) if fields else "unknown")
