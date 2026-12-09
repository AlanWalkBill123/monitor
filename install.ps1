# Monitor Agent for Windows: install, upgrade or uninstall (enhanced fork).
#
# Served by the hub at /install.ps1 with the bundled agent's version and SHA-256
# filled in, and run from an elevated PowerShell as the panel shows:
#
#   & ([scriptblock]::Create((irm 'https://hub.example.com/install.ps1'))) -Server 'https://hub.example.com' -Token '<token>'
#
# A script block runs in the current session. No file is written and the
# execution policy is not changed, so nothing about the machine's PowerShell
# configuration is altered. The token is handed to the agent through an
# environment variable of its process, not its command line, and is removed
# afterwards.
#
# Windows Server 2016 / Windows 10 or later, 64-bit, Windows PowerShell 5.1 or
# PowerShell 7. ASCII only: PowerShell 5.1 reads a downloaded script in the
# console's code page.
param(
    [string] $Server,
    [string] $Token,
    [int] $Interval = 0,
    [switch] $Upgrade,
    [switch] $Uninstall
)

$ErrorActionPreference = 'Stop'
$AgentVersion = '__AGENT_VERSION__'
$AgentSha256 = '__AGENT_SHA256__'

# Thrown, never `exit`: this runs inside the user's own PowerShell window.
function Fail([string] $Message) {
    Write-Host "monitor-agent: $Message" -ForegroundColor Red
    throw "monitor-agent: $Message"
}
function Say([string] $Message) { Write-Host "monitor-agent: $Message" }

$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'run this from an elevated PowerShell (right-click PowerShell, Run as administrator)'
}
if (-not [Environment]::Is64BitOperatingSystem -or [Environment]::OSVersion.Version.Major -lt 10) {
    Fail 'this agent needs 64-bit Windows 10 / Windows Server 2016 or later'
}

$ProgramDir = Join-Path $(if ($env:ProgramW6432) { $env:ProgramW6432 } else { $env:ProgramFiles }) 'Monitor Agent'
$Installed = Join-Path $ProgramDir 'monitor-agent.exe'
$LogFile = Join-Path $env:ProgramData 'monitor-agent\logs\agent.log'
$ConfigFile = Join-Path $env:ProgramData 'monitor-agent\config\agent.env'

if ($Uninstall) {
    if (-not (Test-Path $Installed)) {
        Say 'not installed'
        return
    }
    # A copy outside the program directory, so that directory can go at once.
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("monitor-agent-uninstall-" + [Guid]::NewGuid() + '.exe')
    Copy-Item $Installed $tmp
    try {
        & $tmp uninstall
        if ($LASTEXITCODE -ne 0) { Fail "uninstall failed (exit code $LASTEXITCODE)" }
    } finally {
        Remove-Item $tmp -Force -ErrorAction SilentlyContinue
    }
    Say 'uninstalled'
    return
}

if (-not $Server) { Fail '-Server is required' }
$Server = $Server.TrimEnd('/')
if ($Server -notmatch '^https?://[^\s/]+$') { Fail "-Server must be the hub's base URL, such as https://hub.example.com" }
if (-not $Upgrade -and -not $Token -and -not (Test-Path $ConfigFile)) { Fail '-Token is required for a new installation' }
if ($AgentSha256 -notmatch '^[0-9a-f]{64}$') { Fail 'this hub serves no Windows agent' }

# Enhanced fork (Phase 11.1): a machine without a configuration is a fresh
# install, and gets exposure collection on (choosing this agent and running
# this command on the machine is the opt-in). Anywhere else the machine's own
# setting is kept: an upgrade or reinstall never switches it.
$Fresh = -not (Test-Path $ConfigFile)
# Nothing to do, and no restart, when this exact agent runs already and the
# command asks for nothing else.
if (-not $Fresh -and (Test-Path $Installed) -and
    (Get-FileHash $Installed -Algorithm SHA256).Hash.ToLowerInvariant() -eq $AgentSha256) {
    $saved = @{}
    foreach ($line in Get-Content $ConfigFile) { if ($line -match '^([A-Z_]+)=(.*)$') { $saved[$Matches[1]] = $Matches[2].Trim() } }
    $same = ($Upgrade -or ($saved['MONITOR_SERVER'] -eq $Server -and $saved['MONITOR_TOKEN'] -eq $Token)) -and
        ($Interval -le 0 -or "$Interval" -eq $saved['MONITOR_INTERVAL'])
    $service = Get-Service monitor-agent -ErrorAction SilentlyContinue
    if ($same -and $service -and $service.Status -eq 'Running') {
        Say "monitor-agent $AgentVersion is installed and running with this configuration; nothing to do"
        return
    }
}

# TLS 1.2 for this process only; PowerShell 5.1 may default to older versions.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

# Downloaded into the program directory itself, which only administrators can
# write, so nothing can swap the file between the hash check and its execution.
New-Item -ItemType Directory -Force $ProgramDir | Out-Null
$staged = Join-Path $ProgramDir 'monitor-agent-download.exe'
Remove-Item $staged -Force -ErrorAction SilentlyContinue
Say "downloading monitor-agent $AgentVersion from $Server"
try {
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -UseBasicParsing -Uri "$Server/agent/windows/x86_64" -OutFile $staged
} catch {
    Fail "download failed: $($_.Exception.Message)"
}

try {
    $hash = (Get-FileHash $staged -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $AgentSha256) { Fail "the downloaded file's SHA-256 is $hash, not the expected $AgentSha256; nothing was installed" }
    $bytes = [IO.File]::ReadAllBytes($staged)
    $pe = [BitConverter]::ToInt32($bytes, 0x3c)
    if ($bytes[0] -ne 0x4d -or $bytes[1] -ne 0x5a -or [BitConverter]::ToUInt16($bytes, $pe + 4) -ne 0x8664) {
        Fail 'the downloaded file is not a 64-bit Windows executable; nothing was installed'
    }
    Say "verified SHA-256 $hash"

    $logLines = if (Test-Path $LogFile) { @(Get-Content $LogFile).Count } else { 0 }
    $arguments = @('install')
    if (-not $Upgrade) { $arguments += @('--server', $Server) }
    if ($Interval -gt 0) { $arguments += @('--interval', "$Interval") }
    if ($Fresh -and -not $Upgrade) { $arguments += @('--exposure', 'on') }
    if ($Token) { $env:MONITOR_TOKEN = $Token }
    try {
        & $staged @arguments
        if ($LASTEXITCODE -ne 0) { Fail "installation failed (exit code $LASTEXITCODE)" }
    } finally {
        Remove-Item Env:MONITOR_TOKEN -ErrorAction SilentlyContinue
    }
} finally {
    Remove-Item $staged -Force -ErrorAction SilentlyContinue
}

# Success means the agent reached the hub, not only that the service started.
Say 'waiting for the agent to connect...'
for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep -Milliseconds 500
    $new = if (Test-Path $LogFile) { @(Get-Content $LogFile | Select-Object -Skip $logLines) } else { @() }
    if ($new -match 'connected to ') {
        Say "connected. monitor-agent $AgentVersion is installed as the Windows Service 'monitor-agent'."
        if ($Fresh -and -not $Upgrade) {
            Say "exposure collection is on (listening ports, reported for the hub's exposure monitoring); turn it off with: & '$Installed' install --exposure off"
        }
        return
    }
}
$tail = if (Test-Path $LogFile) { (Get-Content $LogFile -Tail 8) -join "`n" } else { '(no log)' }
Fail "the service is installed but has not connected to the hub yet. Last log lines:`n$tail"
