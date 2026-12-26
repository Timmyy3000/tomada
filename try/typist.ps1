# typist.ps1 <folder>: a person typing in another program. Starts what go.txt asks for, as a program in front would, and says who has the keyboard.
param($dir)
Add-Type -AssemblyName System.Windows.Forms
Add-Type 'using System; using System.Runtime.InteropServices; public class F { [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); }'
$f = New-Object System.Windows.Forms.Form; $f.Text = "Chat"; $f.Width = 700; $f.Height = 500; $f.StartPosition = 'Manual'; $f.Left = 20; $f.Top = 20
$b = New-Object System.Windows.Forms.TextBox; $b.Multiline = $true; $b.Dock = 'Fill'; $f.Controls.Add($b)
$script:n = 0; $script:sent = 0; $script:lost = ""
$t = New-Object System.Windows.Forms.Timer; $t.Interval = 100
$t.Add_Tick({
  $script:n++
  $h = [F]::GetForegroundWindow()
  if ($h -ne $f.Handle) { $p = [uint32]0; [void][F]::GetWindowThreadProcessId($h, [ref]$p); $who = (Get-Process -Id $p -ea 0).Name; if ($who -ne $script:lost) { $script:lost = $who; Add-Content "$dir\lost.txt" "$((Get-Date).ToString('HH:mm:ss.fff')) $who" } } else { $script:lost = "" }
  if ($script:n % 3 -eq 0 -and -not (Test-Path "$dir\rest")) { $script:sent++; [System.Windows.Forms.SendKeys]::Send("x") }
  if (Test-Path "$dir\front") { Remove-Item "$dir\front"; $f.Activate(); [void][F]::SetForegroundWindow($f.Handle) }
  if (Test-Path "$dir\go.txt") { $l = Get-Content "$dir\go.txt" -Encoding utf8; Remove-Item "$dir\go.txt"; $s = New-Object System.Diagnostics.ProcessStartInfo $l[0], $l[1]; $s.UseShellExecute = $false; [void][System.Diagnostics.Process]::Start($s) }
  if ($script:n % 5 -eq 0) { Set-Content "$dir\typed.txt" "$($script:sent) $($b.Text.Length) $([F]::GetForegroundWindow() -eq $f.Handle)" }
  if (Test-Path "$dir\end") { $f.Close() }
})
$f.Add_Shown({ $f.Activate(); $b.Focus(); $t.Start() })
[void]$f.ShowDialog()
