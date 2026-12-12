"""Windowed packaged entry point; --self-test exercises only the demo backend."""

import json
import os
import sys
import traceback
from pathlib import Path

if sys.argv[1:2] == ["--self-test"]:
    result = Path(sys.argv[2]).resolve()
    os.environ["QT_QPA_PLATFORM"] = "offscreen"
    # Always test the backend next to this executable, not a development override.
    os.environ.pop("SC3_RGB_BACKEND", None)
    sys.argv = [sys.argv[0]]
    try:
        from smoke_gui import main

        main()
    except BaseException:
        result.write_text(json.dumps({"ok": False, "error": traceback.format_exc()}, indent=2), encoding="utf-8")
        raise SystemExit(1)
    version = sys.getwindowsversion()
    result.write_text(json.dumps({"ok": True, "mode": "demo", "platform": sys.platform,
                                 "windows_version": [version.major, version.minor, version.build]}), encoding="utf-8")
else:
    from sc3rgb.app import main

    raise SystemExit(main())
