
$ErrorActionPreference = 'SilentlyContinue'
$parent = @@PARENT@@; $flag = @@FLAG@@; $state = @@STATE@@; $dry = @@DRY@@
Add-Type -Namespace OpenGhost -Name Power -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint flags);'
[void][OpenGhost.Power]::SetThreadExecutionState([uint32]2147483649)
function Set-Power([string[]]$a) { if ($dry) { Add-Content -LiteralPath $dry -Value ($a -join ' ') } else { & powercfg @a | Out-Null } }
function Get-Index($scheme, $sub, $setting) {
 $v = [regex]::Matches(((& powercfg /qh $scheme $sub $setting) -join ' '), '0x([0-9a-fA-F]{8})')
 if ($v.Count -lt 2) { return $null }
 return @([Convert]::ToUInt32($v[$v.Count - 2].Groups[1].Value, 16), [Convert]::ToUInt32($v[$v.Count - 1].Groups[1].Value, 16))
}
$kept = @()
if (@@LID@@) {
 $scheme = [regex]::Match(((& powercfg /getactivescheme) -join ' '), '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}').Value
 if ($scheme) {
  foreach ($want in @(@('SUB_BUTTONS', 'LIDACTION', 0, 0), @('SUB_SLEEP', 'STANDBYIDLE', -1, 0))) {
   $was = Get-Index $scheme $want[0] $want[1]
   if ($was -eq $null) { continue }
   $kept += @{ sub = $want[0]; setting = $want[1]; ac = $was[0]; dc = $was[1]; setAc = $want[2]; setDc = $want[3] }
  }
  @{ scheme = $scheme; values = @($kept | ForEach-Object { @{ sub = $_.sub; setting = $_.setting; ac = $_.ac; dc = $_.dc } }) } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $state -Encoding UTF8
  foreach ($k in $kept) {
   if ($k.setAc -ge 0 -and $k.ac -ne $k.setAc) { Set-Power @('/setacvalueindex', $scheme, $k.sub, $k.setting, "$($k.setAc)") }
   if ($k.setDc -ge 0 -and $k.dc -ne $k.setDc) { Set-Power @('/setdcvalueindex', $scheme, $k.sub, $k.setting, "$($k.setDc)") }
  }
  Set-Power @('/setactive', $scheme)
 }
}
while ((Get-Process -Id $parent) -and (Test-Path -LiteralPath $flag)) { Start-Sleep -Seconds 3 }
if ($kept.Count) {
 foreach ($k in $kept) {
  Set-Power @('/setacvalueindex', $scheme, $k.sub, $k.setting, "$($k.ac)")
  Set-Power @('/setdcvalueindex', $scheme, $k.sub, $k.setting, "$($k.dc)")
 }
 Set-Power @('/setactive', $scheme)
}
Remove-Item -LiteralPath $state
[void][OpenGhost.Power]::SetThreadExecutionState([uint32]2147483648)
