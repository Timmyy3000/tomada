# press.ps1 <window handle> <button>|-: what a window has, and one of its buttons pressed by its name.
param($h, $name)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$w = $A::FromHandle([IntPtr][long]$h)
for ($i = 0; $i -lt 20; $i++) {
  $all = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  if ($name -eq 'list') { if ($all.Count -gt 6 -or $i -gt 5) { ($all | % { $_.Current.Name } | ? { $_ }) -join ' | '; exit } }
  else { $b = $all | ? { $_.Current.Name -eq $name -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' } | select -First 1; if ($b) { $b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); "pressed $name"; exit } }
  Start-Sleep -Milliseconds 500
}
"found no $name"; exit 2
