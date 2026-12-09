# Enhanced fork: end-to-end test of the Windows agent against a real hub.
#
# Runs on a disposable Windows machine (CI runner) as administrator, with the
# hub already listening on loopback (in CI: the Linux hub under WSL1). It uses
# the command the panel generates, run in Windows PowerShell 5.1, a throwaway
# node and token, then checks what reaches the hub, reconnection, upgrade,
# tamper refusal and uninstallation.
#   pwsh scripts/custom-windows-e2e.ps1 -Hub http://127.0.0.1:28080 -Password <first-run password> -RestartHub { ... }
param(
    [Parameter(Mandatory)] [string] $Hub,
    [Parameter(Mandatory)] [string] $Password,
    # Stops and starts the hub, for the reconnection check.
    [Parameter(Mandatory)] [scriptblock] $RestartHub
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Pass($what) { Write-Host "PASS: $what" }
function Fail($what) { throw "FAIL: $what" }
function WaitFor([scriptblock] $cond, [string] $what, [int] $seconds = 60) {
    for ($i = 0; $i -lt $seconds * 2; $i++) { try { if (& $cond) { return } } catch {} ; Start-Sleep -Milliseconds 500 }
    Fail "timed out waiting for $what"
}

$session = New-Object Microsoft.PowerShell.Commands.WebRequestSession
function SignIn {
    Invoke-RestMethod "$Hub/api/auth/login" -Method Post -ContentType 'application/json' -Body (@{ password = $Password } | ConvertTo-Json) -WebSession $session | Out-Null
}
# What a browser on an https panel sends with a write.
$panel = @{ Origin = 'https://hub.example.com'; 'Sec-Fetch-Site' = 'same-origin' }
function Api($path, $method = 'Get', $body = $null) {
    $p = @{ Uri = "$Hub/api$path"; Method = $method; WebSession = $session; Headers = $panel }
    if ($body) { $p.Body = ($body | ConvertTo-Json); $p.ContentType = 'application/json' }
    Invoke-RestMethod @p
}
function Node { (Api '/nodes').nodes | Where-Object { $_.name -eq 'win-e2e' } }
# The panel's command, as lib/windows.ts builds it, with the loopback hub
# (the panel itself offers it only on an https domain).
function PanelCommand([string[]] $arguments) {
    "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072; & ([scriptblock]::Create((irm '$Hub/install.ps1'))) $($arguments -join ' ')"
}
function RunPS51([string] $command) {
    $out = powershell.exe -NoProfile -NonInteractive -Command $command 2>&1 | Out-String
    [pscustomobject]@{ Ok = ($LASTEXITCODE -eq 0); Out = $out }
}

SignIn
$versions = Api '/version'
if (-not $versions.windows_agent) { Fail 'the hub bundles no Windows agent' }
$bundled = $versions.windows_agent.version
Pass "hub bundles Windows agent $bundled ($($versions.windows_agent.source))"

Api '/nodes' Post @{ name = 'win-e2e' } | Out-Null
$id = (Node).id
$token = (Api "/nodes/$id/token").token

# ---- a tampered script is refused before anything is installed ----
$script = (Invoke-WebRequest -UseBasicParsing "$Hub/install.ps1").Content
$bad = $script -replace "AgentSha256 = '[0-9a-f]{64}'", ("AgentSha256 = '" + ('0' * 64) + "'")
$badFile = Join-Path $env:RUNNER_TEMP 'tampered.ps1'
Set-Content -Path $badFile -Value $bad -Encoding ascii
$r = RunPS51 "& { `$s = Get-Content -Raw '$badFile'; & ([scriptblock]::Create(`$s)) -Server '$Hub' -Token '$token' }"
if ($r.Ok -or $r.Out -notmatch 'SHA-256') { Fail "a hash mismatch was not refused:`n$($r.Out)" }
if (Get-Service monitor-agent -ErrorAction SilentlyContinue) { Fail 'the service was installed anyway' }
Pass 'an executable that does not match the hash in install.ps1 is refused, nothing installed'

# ---- install with the panel's command, in Windows PowerShell 5.1 ----
$r = RunPS51 (PanelCommand @('-Server', "'$Hub'", '-Token', "'$token'"))
Write-Host $r.Out
if (-not $r.Ok -or $r.Out -notmatch 'connected\.') { Fail 'install' }
Pass 'installed with the generated command in PowerShell 5.1, and the script reported the connection'
# Phase 11.1: a fresh install switches exposure collection on.
$exe = Join-Path (Join-Path $(if ($env:ProgramW6432) { $env:ProgramW6432 } else { $env:ProgramFiles }) 'Monitor Agent') 'monitor-agent.exe'
$config = Join-Path $env:ProgramData 'monitor-agent\config\agent.env'
if (-not (Select-String -Quiet -Path $config -Pattern '^MONITOR_EXPOSURE=1')) { Fail 'a fresh install did not switch exposure collection on' }
if ((& $exe status | Out-String) -notmatch 'exposure collection: on') { Fail 'status does not report collection on' }
Pass 'a fresh install has exposure collection on, with no extra command'

WaitFor { $n = Node; $n.online -and $n.metrics -and $n.metrics.mem_total -gt 0 } 'the node online with metrics'
$n = Node
if ($n.os -notmatch '^Windows') { Fail "os $($n.os)" }
if ($n.agent_version -ne $bundled) { Fail "agent version $($n.agent_version)" }
foreach ($f in 'cpu_name', 'kernel', 'arch', 'virt') { if (-not $n.$f) { Fail "fact $f empty" } }
if ($n.cpu_cores -lt 1 -or $n.mem_total -le 0 -or $n.disk_total -le 0) { Fail 'capacities from the hello' }
$m = $n.metrics
if ($m.mem_used -le 0 -or $m.disk_used -le 0 -or $m.procs -le 0 -or $m.tcp -le 0 -or $m.uptime -le 0) { Fail "metrics: $($m | ConvertTo-Json -Compress)" }
Write-Host "node: $($n | Select-Object os, kernel, arch, virt, cpu_name, cpu_cores, agent_version | ConvertTo-Json -Compress)"
Write-Host "metrics: $($m | ConvertTo-Json -Compress)"
Pass "facts and metrics reach the hub (os '$($n.os)', $($n.cpu_cores) cores, $([math]::Round($n.mem_total / 1GB, 1)) GiB)"

# Reports keep coming: uptime advances (incremental reports after the full one).
$u = $m.uptime
WaitFor { (Node).metrics.uptime -gt $u + 2 } 'later reports'
Pass 'incremental reports keep arriving'

# ---- traffic, as the hub books it ----
WaitFor { (Node).total_rx -gt 0 } 'traffic booked'
$before = (Node).total_rx
$file = Join-Path $env:RUNNER_TEMP 'e2e-download.bin'
$url = 'https://github.com/AlanWalkBill123/monitor/releases/download/custom-v1.6.0.1/monitor-hub-x86_64-unknown-linux-musl'
$size = 0
for ($i = 0; $i -lt 8; $i++) {
    Invoke-WebRequest -UseBasicParsing $url -OutFile $file
    $size += (Get-Item $file).Length
}
# The hub books held readings into the totals about once a minute: wait for
# the download to appear, then one more booking so nothing late is missed.
WaitFor { ((Node).total_rx - $before) -ge 0.97 * $size } 'the download booked' 180
Start-Sleep 70
$ratio = ((Node).total_rx - $before) / $size
Write-Host ('hub booked {0:n3} x a {1:n0}-byte download' -f $ratio, $size)
if ($ratio -lt 0.97 -or $ratio -gt 1.15) { Fail "booked traffic is $ratio x the download" }
Pass 'the hub books the download once (traffic accounting)'

# ---- reconnection ----
Restart-Service monitor-agent
WaitFor { (Node).online } 'the node back after a service restart'
Pass 'reconnects after a service restart'
& $RestartHub
SignIn
WaitFor { (Node).online } 'the node back after a hub restart' 120
Pass 'reconnects after the hub restarts'

# ---- the update command when this agent is current: nothing happens ----
$hash = (Get-FileHash $config).Hash
$pid0 = (Get-CimInstance Win32_Service -Filter "Name='monitor-agent'").ProcessId
foreach ($cmd in @((PanelCommand @('-Server', "'$Hub'", '-Upgrade')), (PanelCommand @('-Server', "'$Hub'", '-Token', "'$token'")))) {
    $r = RunPS51 $cmd
    Write-Host $r.Out
    if (-not $r.Ok -or $r.Out -notmatch 'nothing to do') { Fail 'an up-to-date agent was reinstalled' }
}
if ((Get-CimInstance Win32_Service -Filter "Name='monitor-agent'").ProcessId -ne $pid0) { Fail 'the service was restarted' }
if ((Get-FileHash $config).Hash -ne $hash) { Fail 'the configuration changed' }
Pass 'update and install commands on a current agent: exit successfully, no download, no restart, configuration untouched'

# ---- Phase 11: exposure collection by the installed service (LocalService) ----
# On since the fresh install; the service collects anew when it restarts.
$node = $id
# A session of its own, sent as a plain Cookie header (as the Linux tests do).
$login = Invoke-WebRequest -UseBasicParsing "$Hub/api/auth/login" -Method Post -ContentType 'application/json' -Body (@{ password = $Password } | ConvertTo-Json)
$cookie = (@($login.Headers['Set-Cookie']) | Where-Object { $_ -like 'monitor_session=*' } | Select-Object -First 1).Split(';')[0]
function Expo($path) { Invoke-RestMethod "$Hub/api$path" -Headers @{ Cookie = $cookie } }
$seen = Expo "/exposure/$node"
Write-Host "exposure view of node ${node}: state $($seen.state), collector $($seen.collector | ConvertTo-Json -Compress)"
$tcp = [System.Net.Sockets.TcpListener]::new([Net.IPAddress]::Any, 17101); $tcp.Start()
$tcp6 = [System.Net.Sockets.TcpListener]::new([Net.IPAddress]::IPv6Loopback, 17102); $tcp6.Start()
$udp = [System.Net.Sockets.UdpClient]::new(17103)
Restart-Service monitor-agent
WaitFor { $e = Expo "/exposure/$node"; $e.state -eq 'ok' -and ($e.endpoints | Where-Object { $_.key -eq 't|0.0.0.0|17101' }) } 'a snapshot with the test listeners' 120
$d = Expo "/exposure/$node"
foreach ($k in @('t|0.0.0.0|17101', 't|::1|17102', 'u|0.0.0.0|17103')) {
    if (-not ($d.endpoints | Where-Object { $_.key -eq $k })) { Fail "the service's snapshot lacks $k" }
}
$svc = Get-CimInstance Win32_Service -Filter "Name='monitor-agent'"
if ($svc.StartName -ne 'NT AUTHORITY\LocalService') { Fail "the service runs as $($svc.StartName)" }
$privs = sc.exe qprivs monitor-agent | Out-String
if (@($privs -split "`n" | Where-Object { $_ -match 'Se\w+Privilege' }).Count -ne 1) { Fail "privileges: $privs" }
Write-Host "exposure: $($d.endpoints.Count) endpoints, $($d.collector.rows) rows, $($d.collector.cost_us) us, status $($d.collector.status), sources $(($d.collector.sources | ForEach-Object { $_ -join ' ' }) -join ', ')"
($d | ConvertTo-Json -Depth 6) | Set-Content (Join-Path $env:RUNNER_TEMP 'exposure-windows.json')
Pass "the LocalService service (SeChangeNotifyPrivilege only) reports every test endpoint: $($d.endpoints.Count) in all, $($d.collector.cost_us) us"
$public = (Invoke-WebRequest -UseBasicParsing "$Hub/api/nodes").Content
if ($public -match '17101|exposure') { Fail 'the public node list carries exposure data' }
& $exe install --exposure off | Write-Host
WaitFor { (Expo "/exposure/$node").state -eq 'disabled' } 'collection off'
if (-not ((Expo "/exposure/$node").endpoints | Where-Object { $_.key -eq 't|0.0.0.0|17101' })) { Fail 'switching off dropped what was seen' }
Pass 'switched off on the node: recorded as disabled, the last view kept, nothing read as closed'

# Phase 11.1: a real upgrade (the installed executable differs from the
# bundled one) keeps collection off, as the administrator left it.
$good = (Get-FileHash $exe).Hash
Stop-Service monitor-agent
[IO.File]::AppendAllText($exe, "x")
$r = RunPS51 (PanelCommand @('-Server', "'$Hub'", '-Upgrade'))
Write-Host $r.Out
if (-not $r.Ok -or $r.Out -notmatch 'connected\.') { Fail 'upgrade' }
if ((Get-FileHash $exe).Hash -ne $good) { Fail 'the executable was not replaced by the bundled one' }
if (-not (Select-String -Quiet -Path $config -Pattern '^MONITOR_EXPOSURE=0')) { Fail 'the upgrade changed the exposure setting' }
WaitFor { (Expo "/exposure/$node").state -eq 'disabled' } 'collection still off after the upgrade'
Pass 'an upgrade keeps exposure collection off; the configuration is kept'
$tcp.Stop(); $tcp6.Stop(); $udp.Close()

# The token appears nowhere it should not.
$log = Get-Content -Raw (Join-Path $env:ProgramData 'monitor-agent\logs\agent.log')
if ($log -match $token) { Fail 'token in the agent log' }
if ((Get-CimInstance Win32_Service -Filter "Name='monitor-agent'").PathName -match $token) { Fail 'token in the service command line' }
Pass 'the token is in neither the agent log nor the service command line'

# ---- uninstall ----
$r = RunPS51 (PanelCommand @('-Uninstall'))
Write-Host $r.Out
if (-not $r.Ok) { Fail 'uninstall' }
if (Get-Service monitor-agent -ErrorAction SilentlyContinue) { Fail 'service left' }
if (Test-Path (Join-Path $env:ProgramFiles 'Monitor Agent')) { Fail 'program files left' }
if (Test-Path (Join-Path $env:ProgramData 'monitor-agent')) { Fail 'data left' }
WaitFor { -not (Node).online } 'the node offline after uninstall' 120
Pass 'uninstall command removes the service, program, configuration and logs; the node goes offline'

Write-Host 'all Windows end-to-end checks passed'
