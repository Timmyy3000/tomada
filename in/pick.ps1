# pick.ps1 <folder | CANCEL>: Windows' own folder window of Tomada, by window messages. Says what it found.
param($to) Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public class W { [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c,string t); [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int id);
[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h,int m,IntPtr w,string l); [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,int m,IntPtr w,IntPtr l);
[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h,StringBuilder s,int n); public delegate bool P(IntPtr h,IntPtr l); [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h,P p,IntPtr l);
[DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h,StringBuilder s,int n); [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
public static string All(IntPtr h){ var o=new StringBuilder(); EnumChildWindows(h,(c,l)=>{ var a=new StringBuilder(80); var b=new StringBuilder(80); GetClassName(c,a,80); GetWindowText(c,b,80); int i=GetDlgCtrlID(c); if(a.ToString()=="Edit"||a.ToString()=="Button") o.Append(a+":"+i+":"+b+" "); return true; },IntPtr.Zero); return o.ToString(); } }
'@
$h=[IntPtr]::Zero; for($i=0;$i -lt 40 -and $h -eq [IntPtr]::Zero;$i++){ Start-Sleep -Milliseconds 250; $h=[W]::FindWindow('#32770','Folder for this project') }
if($h -eq [IntPtr]::Zero){ 'no window'; exit }; Start-Sleep -Milliseconds 1500; "window with $([W]::All($h))"
if($to -eq 'CANCEL'){ [void][W]::PostMessage($h,0x111,[IntPtr]2,[W]::GetDlgItem($h,2)) } else { [void][W]::SendMessage([W]::GetDlgItem($h,1152),0xC,[IntPtr]::Zero,$to); Start-Sleep -Milliseconds 600
  for($n=1;$n -le 4 -and [W]::FindWindow('#32770','Folder for this project') -ne [IntPtr]::Zero;$n++){ $t=New-Object System.Text.StringBuilder 300; [void][W]::GetWindowText([W]::GetDlgItem($h,1152),$t,300); "try ${n}: field '$t'"
    if($n -eq 3){ [void][W]::SendMessage([W]::GetDlgItem($h,1152),0xC,[IntPtr]::Zero,$to) }
    if($n % 2){ [void][W]::PostMessage([W]::GetDlgItem($h,1),0xF5,[IntPtr]::Zero,[IntPtr]::Zero) } else { [void][W]::PostMessage($h,0x111,[IntPtr]1,[W]::GetDlgItem($h,1)) }; Start-Sleep -Milliseconds 1800
    $box=[W]::FindWindow('#32770','Folder for this project'); if($box -ne [IntPtr]::Zero -and $box -ne $h){ $m=''; "a second window: $([W]::All($box))"; [void][W]::PostMessage($box,0x10,[IntPtr]::Zero,[IntPtr]::Zero); Start-Sleep -Milliseconds 700 } } }
Start-Sleep 2; "still open: $([W]::FindWindow('#32770','Folder for this project') -ne [IntPtr]::Zero)"
; "folder there for me: $(Test-Path $to)"; Add-Type -AssemblyName System.Windows.Forms,System.Drawing; try { $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; ([System.Drawing.Graphics]::FromImage($i)).CopyFromScreen(0,0,0,0,$i.Size); $i.Save("C:\out\desk-$($to -replace '\W','').png") } catch { "no picture: $_" }
