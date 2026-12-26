Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force C:\out | Out-Null
function Shot($n) { $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); $i.Save("C:\out\$n.png"); $i.Dispose(); "shot $n $($b.Width)x$($b.Height)" }
function UserPath { [Environment]::GetEnvironmentVariable('PATH','User') }
function Find($n) { $all=([Environment]::GetEnvironmentVariable('PATH','Machine')+';'+(UserPath)).Split(';') | ? { $_ }; foreach ($d in $all) { $d=[Environment]::ExpandEnvironmentVariables($d); foreach ($e in 'exe','cmd') { if (Test-Path "$d\$n.$e") { "FOUND $n on the PATH a new program gets: $d\$n.$e" } } } }
