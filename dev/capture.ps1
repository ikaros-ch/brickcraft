param([string]$Out, [string]$ArgsLine, [int]$Wait = 15, [string]$Steps = "")
# Starts BrickCraft (its own copy) with the given arguments, waits, optionally plays mouse
# drags ("L|R ax ay bx by; ..." in client pixels, or "C x y" for a click), saves a window picture.
Add-Type @"
using System; using System.Runtime.InteropServices;
public class WinCap {
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, IntPtr e);
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
 [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
 [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
}
"@
Add-Type -AssemblyName System.Drawing
$env:LDRAWDIR = "C:\Program Files\Studio 2.0\ldraw"
$env:BRICKCRAFT_DATA_DIR = "$env:TEMP\bc-drag-data"
$exe = Join-Path $PSScriptRoot "..\target\rel\release\brickcraft.exe"
$p = Start-Process $exe -ArgumentList $ArgsLine -PassThru
Start-Sleep -Seconds $Wait
$p.Refresh()
$h = $p.MainWindowHandle
[WinCap]::SetForegroundWindow($h) | Out-Null
Start-Sleep -Milliseconds 500
$pt = New-Object WinCap+POINT
[WinCap]::ClientToScreen($h, [ref]$pt) | Out-Null
$cr = New-Object WinCap+RECT
[WinCap]::GetClientRect($h, [ref]$cr) | Out-Null
foreach ($s in $Steps.Split(';')) {
    $t = $s.Trim().Split(' ')
    if ($t[0] -eq 'C' -and $t.Count -ge 3) {
        [WinCap]::SetCursorPos($pt.X + [int]$t[1], $pt.Y + [int]$t[2]) | Out-Null; Start-Sleep -Milliseconds 200
        [WinCap]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 80; [WinCap]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Seconds 2
        continue
    }
    if ($t.Count -lt 5) { continue }
    $down, $up = if ($t[0] -eq 'R') { 8, 16 } else { 2, 4 }
    $ax, $ay, $bx, $by = [int]$t[1], [int]$t[2], [int]$t[3], [int]$t[4]
    [WinCap]::SetCursorPos($pt.X + $ax, $pt.Y + $ay) | Out-Null; Start-Sleep -Milliseconds 300
    [WinCap]::mouse_event($down, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Milliseconds 200
    for ($i = 1; $i -le 20; $i++) { [WinCap]::SetCursorPos([int]($pt.X + $ax + ($bx - $ax) * $i / 20), [int]($pt.Y + $ay + ($by - $ay) * $i / 20)) | Out-Null; Start-Sleep -Milliseconds 30 }
    Start-Sleep -Milliseconds 200
    [WinCap]::mouse_event($up, 0, 0, 0, [IntPtr]::Zero); Start-Sleep -Seconds 3
}
$bmp = New-Object System.Drawing.Bitmap $cr.R, $cr.B
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($pt.X, $pt.Y, 0, 0, $bmp.Size)
$bmp.Save($Out)
$g.Dispose(); $bmp.Dispose()
Stop-Process -Id $p.Id
