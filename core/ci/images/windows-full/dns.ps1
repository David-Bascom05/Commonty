# In the provisioning VM only: every name resolves to the one address QEMU
# forwards to the build's replay server (replay.py); no IPv6 answers.
# Windows' own form of ubuntu-full/dns.py.
param([string]$Listen = '127.0.0.1', [string]$Address = '10.0.2.100')
$ip = [Net.IPAddress]::Parse($Address).GetAddressBytes()
$udp = New-Object Net.Sockets.UdpClient (New-Object Net.IPEndPoint ([Net.IPAddress]::Parse($Listen)), 53)
while ($true) {
    $peer = New-Object Net.IPEndPoint ([Net.IPAddress]::Any), 0
    $q = $udp.Receive([ref]$peer)
    if ($q.Length -lt 12) { continue }
    $i = 12
    while ($i -lt $q.Length -and $q[$i] -ne 0) { $i += $q[$i] + 1 }
    $end = $i + 5
    if ($end -gt $q.Length) { continue }
    $qtype = $q[$i + 1] * 256 + $q[$i + 2]
    $answer = @()
    if ($qtype -eq 1) { $answer = [byte[]](0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4) + $ip }
    $flags = 0x8180 -bor (($q[2] -band 1) -shl 8)
    $header = [byte[]]($q[0], $q[1], ($flags -shr 8), ($flags -band 0xff), 0, 1, 0, $(if ($answer.Count) { 1 } else { 0 }), 0, 0, 0, 0)
    $reply = [byte[]]($header + $q[12..($end - 1)] + $answer)
    [void]$udp.Send($reply, $reply.Length, $peer)
}
