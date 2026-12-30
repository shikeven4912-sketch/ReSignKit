import json, pathlib, subprocess
metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--format-version","1","--filter-platform","aarch64-apple-darwin"]))
for pkg in metadata["packages"]:
    if not pkg["source"]: continue
    print("\n",pkg["name"],pkg["version"],pkg["license"],pkg["repository"] or "",sep=" ")
    root=pathlib.Path(pkg["manifest_path"]).parent
    for f in sorted(root.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE","LICENCE","COPYING","NOTICE","COPYRIGHT")):
            print(f.read_text(errors="replace"))
