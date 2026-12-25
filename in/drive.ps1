# drive.ps1: a second real drive E: in Windows Sandbox, as System.
"create vdisk file=C:\second.vhdx maximum=2048 type=expandable`nselect vdisk file=C:\second.vhdx`nattach vdisk`ncreate partition primary`nformat fs=ntfs quick label=Second`nassign letter=E" | Out-File C:\second.txt -Encoding ascii
diskpart /s C:\second.txt | Out-File C:\out\drive.txt -Encoding utf8
