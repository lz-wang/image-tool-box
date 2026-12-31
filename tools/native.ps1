# Run with pwsh 7 on Windows 11 in an isolated test folder.
param(
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$SHA256,
    [Parameter(Mandatory)][string]$Data
)
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant().Replace("x64","amd64")
$actual = (Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
$name = Split-Path $Archive -Leaf
if ($actual -ne $SHA256 -or $name -notmatch "^itb_([0-9a-z.-]+)_windows_$arch\.zip$") { throw "Wrong archive or host" }
$version = $Matches[1]
$dir = Join-Path (Get-Location) ("trial-" + [guid]::NewGuid().ToString("N"))
$bin = Join-Path $dir "安装目录"
$exe = Join-Path $bin "itb.exe"
$envPath = $env:Path
$cache = $env:LOCALAPPDATA
$oldTemp = $env:TEMP
$oldTmp = $env:TMP
$oldToken = $env:ITB_API_TOKEN
function Invoke-TestProgram {
    param([string[]]$Arguments,[int]$Expected = 0)
    $output = & $exe @Arguments --json
    if ($LASTEXITCODE -ne $Expected) { throw "Unexpected result $LASTEXITCODE for $($Arguments[0]) $output" }
    return ($output | ConvertFrom-Json)
}
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath $bin
    foreach ($f in @("rm.png","micro.png","frame.gif","blank.png","bad.jpg")) {
        Copy-Item -LiteralPath (Join-Path $Data $f) -Destination $dir
    }
    foreach ($f in @("itb.bash","_itb","itb.fish","_itb.ps1")) {
        if ((Get-Item -LiteralPath (Join-Path $bin "completions" $f)).Length -lt 100) { throw "Missing completion" }
    }
    & (Join-Path $bin "completions" "_itb.ps1")
    Push-Location $dir
    try {
        $env:Path = ""
        $env:TEMP = $env:TMP = $dir
        $env:LOCALAPPDATA = (New-Item -ItemType Directory -Path "cache").FullName
        $env:ITB_API_TOKEN = ""
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $v = & $exe --version
        $timer.Stop()
        if ($v -ne "itb v$version") { throw "Wrong version" }
        $file = "相册-测试.png"
        $null = Invoke-TestProgram @("barcode","encode","qr","中文测试","-o",$file)
        foreach ($f in @($file,"rm.png","micro.png","blank.png")) {
            $r = Invoke-TestProgram @("barcode","decode",$f)
            if ($f -eq "blank.png") {
                if ($r.codes.Count -ne 0) { throw "False positive" }
            } else {
                $expected = if ($f -eq $file) {"中文测试"} else {"12345"}
                $sym = if ($f -eq $file) {"qr"} elseif ($f -eq "rm.png") {"rmqr"} else {"micro-qr"}
                if ($r.codes.Count -ne 1 -or $r.codes[0].text -ne $expected -or $r.codes[0].symbology -ne $sym -or $r.codes[0].points.Count -ne 4) { throw "Barcode $f" }
            }
        }
        $null = Invoke-TestProgram @("inspect","bad.jpg","--strict","--full-decode") 1
        if ((Invoke-TestProgram @("inspect","frame.gif","--frames","--strict")).image.frame_count -ne 3) { throw "Bad frame count" }
        $null = Invoke-TestProgram @("anim","frame","frame.gif","--index","1","-o","提取.png")
        $null = Invoke-TestProgram @("convert","提取.png","-o","sample.webp","--lossless")
        if ((Invoke-TestProgram @("inspect","sample.webp","--full-decode","--strict")).image.width -ne 160) { throw "WebP failed" }
        $null = Invoke-TestProgram @("resize",$file,"--width","100","-o","提取.png") 1
        $null = Invoke-TestProgram @("resize",$file,"--width","100","-o","提取.png","--if-exists","replace")
        if ((Invoke-TestProgram @("inspect","提取.png")).image.width -ne 100) { throw "Replace failed" }
        $null = Invoke-TestProgram @("compress","blank.png","--in-place")
        if ((Invoke-TestProgram @("inspect","blank.png","--strict")).image.width -ne 160) { throw "In-place failed" }
        $before = (Get-FileHash -LiteralPath "提取.png").Hash
        $null = Invoke-TestProgram @("resize","bad.jpg","--width","30","-o","提取.png","--if-exists","replace") 1
        if ((Get-FileHash -LiteralPath "提取.png").Hash -ne $before) { throw "Damaged target" }
        $p = Start-Process -FilePath $exe -ArgumentList "serve --no-auth --addr 127.0.0.1:0" -RedirectStandardError "$dir\server.log" -PassThru -NoNewWindow
        try {
            for ($i=0; $i -lt 100; $i++) {
                $log = Get-Content -LiteralPath "$dir\server.log" -Raw
                if ($log -match "127\.0\.0\.1:(\d+)/api/v1/health") { $port = $Matches[1]; break }
                if ($p.HasExited) { throw "Server exited" }
                Start-Sleep -Milliseconds 50
            }
            if (!$port) { throw "No server" }
            $api = "http://127.0.0.1:$port/api/v1"
            if ((Invoke-RestMethod "$api/health" -NoProxy).status -ne "ok") { throw "Health failed" }
            if ((Invoke-RestMethod "$api/inspect" -NoProxy -Method Post -Form @{input=(Get-Item blank.png)}).image.width -ne 160) { throw "Inspect failed" }
        } finally {
            if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
        }
        $bytes = (Get-ChildItem -LiteralPath $env:LOCALAPPDATA -Recurse -File | Measure-Object Length -Sum).Sum
        [ordered]@{target="itb-windows-$arch";system=[Environment]::OSVersion.Version.ToString();archive=$actual;version=$version;first_ms=$timer.Elapsed.TotalMilliseconds;cache_bytes=[long]$bytes;tests="cli barcode animation webp conflict replace in-place failed-replace http powershell"} | ConvertTo-Json -Compress
    } finally {
        Pop-Location
    }
} finally {
    $env:Path = $envPath
    $env:TEMP = $oldTemp
    $env:TMP = $oldTmp
    $env:LOCALAPPDATA = $cache
    $env:ITB_API_TOKEN = $oldToken
    Remove-Item -LiteralPath $dir -Recurse -Force
    if (Test-Path -LiteralPath $dir) { throw "Cleanup incomplete" }
}
