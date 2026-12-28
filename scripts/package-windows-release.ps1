<#
.SYNOPSIS
    Portable Windows release staging, PE DLL audit, and clean-PATH worker smoke check for Fovea.
.DESCRIPTION
    Resolves Cargo target_directory dynamically via `cargo metadata` (no hardcoded user paths),
    stages `memex-worker.exe`, `DirectML.dll`, `pdfium.dll` (and optionally app-local MSVC CRT DLLs),
    audits PE import tables, inspects the MSI directory layout if built, and verifies `memex-worker.exe`
    starts and responds under a minimal clean PATH (`C:\Windows\System32;C:\Windows`) with FOVEA_FORCE_CPU=1.
.PARAMETER AuditOnly
    Runs only the audit and clean-PATH smoke test without regenerating the Tauri bundle.
.PARAMETER IncludeVcRuntime
    Copies app-local MSVC CRT runtime DLLs (msvcp140*.dll, vcruntime140*.dll) from System32 into staging
    so clean Windows VMs/Sandboxes without VC++ Redistributable can launch Fovea out of the box.
.PARAMETER BuildBundle
    Runs `cargo tauri build` with a dynamically generated overlay config pointing to the staging directory.
#>
param(
    [switch]$AuditOnly,
    [switch]$IncludeVcRuntime,
    [switch]$BuildBundle,
    [string]$PdfiumDll = ""
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $metaJson = cargo metadata --no-deps --format-version 1 | Out-String
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed" }
    $meta = $metaJson | ConvertFrom-Json
    $targetDir = $meta.target_directory
    $releaseDir = Join-Path $targetDir "release"

    $devRoot = if ($env:FOVEA_DEV_DIR) { $env:FOVEA_DEV_DIR } else { Join-Path $env:LOCALAPPDATA "memex-dev" }
    if (-not $PdfiumDll) {
        $PdfiumDll = Join-Path $devRoot "bin\pdfium.dll"
    }
    $stageDir = Join-Path $devRoot "bundle_stage"
    $modelsDir = Join-Path $devRoot "models"

    Write-Host "=== Fovea Windows Release Audit ==="
    Write-Host "Repo:    $repoRoot"
    Write-Host "Release: $releaseDir"
    Write-Host "Stage:   $stageDir"
    Write-Host "PDFium:  $PdfiumDll"

    # 1. Verify required binaries exist
    $required = @(
        (Join-Path $releaseDir "memex-worker.exe"),
        (Join-Path $releaseDir "DirectML.dll"),
        $PdfiumDll
    )
    foreach ($f in $required) {
        if (-not (Test-Path $f)) { throw "Missing required artifact: $f" }
    }

    # 2. Populate staging dir cleanly (unless -AuditOnly and already populated)
    if (-not $AuditOnly -or -not (Test-Path $stageDir)) {
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
        Copy-Item (Join-Path $releaseDir "memex-worker.exe") (Join-Path $stageDir "memex-worker.exe") -Force
        Copy-Item (Join-Path $releaseDir "DirectML.dll") (Join-Path $stageDir "DirectML.dll") -Force
        Copy-Item $PdfiumDll (Join-Path $stageDir "pdfium.dll") -Force
        if ($IncludeVcRuntime) {
            $rootCrtDir = Join-Path $devRoot "bundle_stage_root"
            New-Item -ItemType Directory -Force -Path $rootCrtDir | Out-Null
            foreach ($dll in @("msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll")) {
                $sys = Join-Path $env:SystemRoot "System32\$dll"
                if (Test-Path $sys) {
                    Copy-Item $sys (Join-Path $stageDir $dll) -Force
                    Copy-Item $sys (Join-Path $rootCrtDir $dll) -Force
                }
            }
        }
    }

    # 3. Audit PE import tables using Python (zero external dependencies)
    $peScript = @'
import pathlib, struct, sys

def pe_imports(path):
    data = pathlib.Path(path).read_bytes()
    pe_off = struct.unpack_from("<I", data, 0x3c)[0]
    magic = struct.unpack_from("<H", data, pe_off + 24)[0]
    is_pe32p = magic == 0x20b
    num_sec = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_size = struct.unpack_from("<H", data, pe_off + 20)[0]
    imp_rva = struct.unpack_from("<I", data, pe_off + 24 + (120 if is_pe32p else 104))[0]
    sec_off = pe_off + 24 + opt_size
    secs = []
    for i in range(num_sec):
        o = sec_off + i * 40
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", data, o + 8)
        secs.append((vaddr, max(vsize, rsize), rptr))
    def rva_to_off(rva):
        for va, sz, rp in secs:
            if va <= rva < va + sz:
                return rp + (rva - va)
        return None
    def read_cstr(off):
        return data[off:data.index(b"\x00", off)].decode("ascii", errors="replace")
    dlls = []
    if imp_rva:
        off = rva_to_off(imp_rva)
        while off is not None:
            _, _, _, name_rva, _ = struct.unpack_from("<IIIII", data, off)
            if name_rva == 0:
                break
            dlls.append(read_cstr(rva_to_off(name_rva)))
            off += 20
    return dlls

for arg in sys.argv[1:]:
    p = pathlib.Path(arg)
    if p.exists():
        imports = pe_imports(p)
        crt = [d for d in imports if d.lower().startswith(("msvcp", "vcruntime"))]
        ort = [d for d in imports if "onnxruntime" in d.lower()]
        dml = [d for d in imports if "directml" in d.lower()]
        print(f"[PE] {p.name:<22} crt={crt} ort_dll={ort} dml_dll={dml} total_imports={len(imports)}")
'@
    $pyArgs = @(
        (Join-Path $releaseDir "tauri-app.exe"),
        (Join-Path $stageDir "memex-worker.exe"),
        (Join-Path $stageDir "DirectML.dll"),
        (Join-Path $stageDir "pdfium.dll")
    )
    $tmpPe = [System.IO.Path]::Combine([System.IO.Path]::GetTempPath(), "fovea_pe_audit.py")
    [System.IO.File]::WriteAllText($tmpPe, $peScript, [System.Text.UTF8Encoding]::new($false))
    try {
        python $tmpPe @pyArgs
        if ($LASTEXITCODE -ne 0) { throw "PE audit failed" }
    } finally {
        Remove-Item $tmpPe -Force -ErrorAction SilentlyContinue
    }

    # 4. Audit staging directory contents & compare file sizes with release dir
    Write-Host "=== Staging contents ==="
    Get-ChildItem $stageDir -File | Select-Object Name, Length | Format-Table -AutoSize
    $wSrc = (Get-Item (Join-Path $releaseDir "memex-worker.exe")).Length
    $wStg = (Get-Item (Join-Path $stageDir "memex-worker.exe")).Length
    if ($wSrc -ne $wStg) {
        Write-Warning "bundle_stage/memex-worker.exe ($wStg B) differs in size from target/release/memex-worker.exe ($wSrc B) — re-stage before building installers."
    }

    # 5. Clean-PATH sandbox smoke test of memex-worker.exe with FOVEA_FORCE_CPU=1
    if (Test-Path $modelsDir) {
        $sandbox = Join-Path $devRoot "bundle_audit_sandbox\resources"
        if (Test-Path (Split-Path -Parent $sandbox)) {
            Remove-Item (Split-Path -Parent $sandbox) -Recurse -Force
        }
        New-Item -ItemType Directory -Force -Path $sandbox | Out-Null
        Copy-Item "$stageDir\*" $sandbox -Force

        $smokePy = @'
import json, os, subprocess, sys

worker = sys.argv[1]
models_dir = sys.argv[2]
pdfium_dll = sys.argv[3]

env = {
    "SYSTEMROOT": os.environ["SYSTEMROOT"],
    "WINDIR": os.environ["WINDIR"],
    "TEMP": os.environ["TEMP"],
    "TMP": os.environ["TMP"],
    "PATH": os.path.join(os.environ["SYSTEMROOT"], "System32") + ";" + os.environ["SYSTEMROOT"],
    "FOVEA_FORCE_CPU": "1",
}
proc = subprocess.Popen(
    [worker, "--models-dir", models_dir, "--pdfium-dll", pdfium_dll, "--ocr-device", "cpu", "--force-cpu"],
    stdin=subprocess.PIPE,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True,
    cwd=os.path.dirname(worker),
    env=env,
)
reqs = [
    {"req_id": 1, "payload": {"op": "embed_text", "query": "codigo oscuro"}},
    {"req_id": 2, "payload": {"op": "shutdown"}},
]
proc.stdin.write("\n".join(json.dumps(r) for r in reqs) + "\n")
proc.stdin.flush()
out_lines = [ln.rstrip("\r") for ln in proc.stdout.read().split("\n")]
err_text = proc.stderr.read()
rc = proc.wait(timeout=60)
prefix = "\x1eFOVEA_JSON:"
framed = [ln for ln in out_lines if ln.startswith(prefix)]
if rc != 0 or len(framed) < 2:
    print("STDERR:", err_text, file=sys.stderr)
    print("STDOUT:", out_lines, file=sys.stderr)
    sys.exit(1)
r1 = json.loads(framed[0].removeprefix(prefix))
assert r1["payload"]["status"] == "text_embedding", r1
vec = r1["payload"]["vec_int8"]
assert len(vec) == 768 and any(v != 0 for v in vec), "Invalid embedding"
print(f"[CLEAN-PATH] OK rc={rc} dims={len(vec)} nonzero={sum(1 for v in vec if v != 0)} path={env['PATH']}")
'@
        $tmpSmoke = [System.IO.Path]::Combine([System.IO.Path]::GetTempPath(), "fovea_clean_path_smoke.py")
        [System.IO.File]::WriteAllText($tmpSmoke, $smokePy, [System.Text.UTF8Encoding]::new($false))
        try {
            python $tmpSmoke (Join-Path $sandbox "memex-worker.exe") $modelsDir (Join-Path $sandbox "pdfium.dll")
            if ($LASTEXITCODE -ne 0) { throw "Clean-PATH sandbox worker smoke test failed" }
        } finally {
            Remove-Item $tmpSmoke -Force -ErrorAction SilentlyContinue
        }
        Remove-Item (Split-Path -Parent $sandbox) -Recurse -Force
    }

    # 6. Inspect MSI if present
    $msiDir = Join-Path $releaseDir "bundle\msi"
    if (Test-Path $msiDir) {
        $msi = Get-ChildItem $msiDir -Filter "*.msi" | Select-Object -First 1
        if ($msi) {
            Write-Host "=== MSI Directory Table: $($msi.Name) ==="
            $wi = New-Object -ComObject WindowsInstaller.Installer
            $db = $wi.GetType().InvokeMember("OpenDatabase", "InvokeMethod", $null, $wi, @($msi.FullName, 0))
            $q = "SELECT File.FileName, Directory.DefaultDir FROM File, Component, Directory WHERE File.Component_ = Component.Component AND Component.Directory_ = Directory.Directory"
            $view = $db.GetType().InvokeMember("OpenView", "InvokeMethod", $null, $db, @($q))
            $view.GetType().InvokeMember("Execute", "InvokeMethod", $null, $view, $null)
            while ($rec = $view.GetType().InvokeMember("Fetch", "InvokeMethod", $null, $view, $null)) {
                $fn = $rec.GetType().InvokeMember("StringData", "GetProperty", $null, $rec, @(1))
                $dd = $rec.GetType().InvokeMember("StringData", "GetProperty", $null, $rec, @(2))
                Write-Host ("  {0,-40} -> {1}" -f $fn, $dd)
            }
        }
    }

    # 7. Optional full bundle rebuild using dynamic overlay (zero hardcoded absolute user paths in repo)
    if ($BuildBundle) {
        $overlayPath = Join-Path $devRoot "tauri.release.generated.json"
        $stageSlash = ($stageDir.Replace('\', '/').TrimEnd('/')) + "/"
        $resourcesMap = [ordered]@{ $stageSlash = "resources/" }
        if ($IncludeVcRuntime) {
            $rootCrtDir = Join-Path $devRoot "bundle_stage_root"
            foreach ($dll in @("msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll")) {
                $dllPath = Join-Path $rootCrtDir $dll
                if (Test-Path $dllPath) {
                    $resourcesMap[$dllPath.Replace('\', '/')] = $dll
                }
            }
        }
        $overlay = @{ bundle = @{ resources = $resourcesMap } } | ConvertTo-Json -Depth 4
        [System.IO.File]::WriteAllText($overlayPath, $overlay, [System.Text.UTF8Encoding]::new($false))
        Write-Host "Running tauri build with dynamic overlay $overlayPath ..."
        pnpm tauri build --config $overlayPath
        if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
    }
}
finally {
    Pop-Location
}
