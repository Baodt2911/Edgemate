import runpy
from pathlib import Path

classify = runpy.run_path(str(Path(__file__).with_name("renderer-report.py")))["classify"]


def test_classify():
    assert classify("SIGSEGV", ["libnvidia-eglcore.so"]) == "egl-frame"
    assert classify("SIGABRT", ["libwebkit2gtk"]) == "webkit-abort"
    assert classify("SIGSEGV", []) == "unknown"


test_classify()
print("PASS: renderer classification")
