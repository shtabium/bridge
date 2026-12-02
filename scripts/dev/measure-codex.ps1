$ErrorActionPreference = 'Stop'
# Content-free read of the official package's visible main window client size.
$package = Get-AppxPackage -Name OpenAI.Codex | Where-Object PackageFamilyName -eq 'OpenAI.Codex_2p2nqsd0c76g0' | Select-Object -First 1
if (-not $package) { throw 'The official Codex package is not installed for this user.' }
$manifest = Get-AppxPackageManifest $package
$app = @($manifest.Package.Applications.Application | Where-Object Id -eq 'App')[0]
if (-not $app) { throw 'Codex application entry not found.' }
$expected = [IO.Path]::GetFullPath((Join-Path $package.InstallLocation $app.Executable))
$processes = @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($expected)) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $expected })
if (-not $processes) { throw 'Open a Codex main window, then click Refresh size.' }
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class BridgePreviewWindow {
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc callback, IntPtr p);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
  public class Size { public int width, height; public uint dpi; public bool foreground; }
  public static Size[] Measure(uint[] ids) {
    var results = new List<Size>();
    SetThreadDpiAwarenessContext(new IntPtr(-4));
    EnumWindows((h,p) => {
      uint id; GetWindowThreadProcessId(h,out id);
      if (Array.IndexOf(ids,id)<0 || !IsWindowVisible(h) || IsIconic(h)) return true;
      Rect r; if (!GetClientRect(h,out r)) return true;
      uint dpi=GetDpiForWindow(h); if(dpi==0) dpi=96;
      int w=(int)Math.Round((r.Right-r.Left)*96.0/dpi);
      int height=(int)Math.Round((r.Bottom-r.Top)*96.0/dpi);
      if(w>=700 && height>=400) results.Add(new Size {width=w,height=height,dpi=dpi,foreground=h==GetForegroundWindow()});
      return true;
    },IntPtr.Zero);
    return results.ToArray();
  }
}
'@
$windows = @([BridgePreviewWindow]::Measure([uint32[]]@($processes.Id)) | Sort-Object @{Expression='foreground';Descending=$true}, @{Expression={$_.width*$_.height};Descending=$true})
if (-not $windows) { throw 'Restore a Codex main window, then click Refresh size.' }
$window = $windows[0]
@{width=$window.width;height=$window.height;dpi=$window.dpi;source='Official Codex client area';windows=$windows.Count} | ConvertTo-Json -Compress
