# Batch helper for Mac Desktop: the Start-menu app list, jumbo app icons and file
# descriptions. Reads one JSON request per line on stdin, writes one JSON response per line
# on stdout. Runs separately from host.ps1 so slow batches never hold up volume, media or
# the Windows key; the app starts it on demand and closes it when it has been idle.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::InputEncoding = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class MdIcons {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct SHFILEINFO {
    public IntPtr hIcon; public int iIcon; public uint dwAttributes;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szDisplayName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string szTypeName;
  }
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
  static extern IntPtr SHGetFileInfo(IntPtr pidl, uint attr, ref SHFILEINFO psfi, uint cb, uint flags);
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
  static extern int SHParseDisplayName(string name, IntPtr bc, out IntPtr pidl, uint sfgaoIn, out uint sfgaoOut);
  [DllImport("shell32.dll", EntryPoint = "#727")]
  static extern int SHGetImageList(int iImageList, ref Guid riid, out IntPtr ppv);
  [DllImport("comctl32.dll")]
  static extern IntPtr ImageList_GetIcon(IntPtr himl, int i, int flags);
  [DllImport("user32.dll")]
  static extern bool DestroyIcon(IntPtr h);
  [DllImport("ole32.dll")]
  static extern void CoTaskMemFree(IntPtr p);

  const int CANVAS = 256;
  // The Dock's own icons are a superellipse (n = 5) filling 92 % of their box
  // (src/renderer/common/icons.js); every extracted icon is brought to that same shape and
  // size so a row of icons looks like one set.
  const float SHAPE = 0.92f;
  const float GLYPH = 0.62f; // logo size on a plate

  // Returns "tile", "plate" or null (no icon).
  public static string Save(string name, string outPath) {
    IntPtr pidl; uint o;
    if (SHParseDisplayName(name, IntPtr.Zero, out pidl, 0, out o) != 0 || pidl == IntPtr.Zero) return null;
    var info = new SHFILEINFO();
    try {
      // SHGFI_SYSICONINDEX | SHGFI_PIDL
      if (SHGetFileInfo(pidl, 0, ref info, (uint)Marshal.SizeOf(info), 0x4000 | 0x8) == IntPtr.Zero) return null;
    } finally { CoTaskMemFree(pidl); }
    Guid iid = new Guid("46EB5926-582E-4017-9FDF-E8998DAA0950");
    IntPtr himl;
    if (SHGetImageList(4 /* SHIL_JUMBO */, ref iid, out himl) != 0) return null;
    IntPtr hIcon = ImageList_GetIcon(himl, info.iIcon, 1 /* ILD_TRANSPARENT */);
    if (hIcon == IntPtr.Zero) return null;
    try {
      using (var ico = Icon.FromHandle(hIcon))
      using (var bmp = ico.ToBitmap()) {
        string kind;
        using (var final = Normalize(bmp, out kind)) {
          if (final == null) return null;
          final.Save(outPath, ImageFormat.Png);
        }
        return kind;
      }
    } finally { DestroyIcon(hIcon); }
  }

  static GraphicsPath Squircle(float cx, float cy, float r) {
    var pts = new PointF[160];
    for (int i = 0; i < pts.Length; i++) {
      double t = i * 2.0 * Math.PI / pts.Length;
      double ct = Math.Cos(t), st = Math.Sin(t);
      pts[i] = new PointF(
        (float)(cx + r * Math.Sign(ct) * Math.Pow(Math.Abs(ct), 0.4)),
        (float)(cy + r * Math.Sign(st) * Math.Pow(Math.Abs(st), 0.4)));
    }
    var p = new GraphicsPath();
    p.AddPolygon(pts);
    return p;
  }

  static Graphics Hq(Bitmap b) {
    var g = Graphics.FromImage(b);
    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
    g.SmoothingMode = SmoothingMode.AntiAlias;
    g.CompositingQuality = CompositingQuality.HighQuality;
    return g;
  }

  // Windows icons come in every shape and size: full-bleed squares, small 32/48 px icons in
  // an empty 256 px canvas, round logos, documents. Square-ish opaque icons ("tiles") are
  // scaled to the squircle and clipped to it; everything else sits on a squircle plate, the
  // way macOS shows icons that don't follow its grid.
  static Bitmap Normalize(Bitmap b, out string kind) {
    kind = null;
    int W = b.Width, H = b.Height;
    var data = b.LockBits(new Rectangle(0, 0, W, H), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
    int stride = data.Stride;
    byte[] px = new byte[stride * H];
    Marshal.Copy(data.Scan0, px, 0, px.Length);
    b.UnlockBits(data);
    int minX = W, minY = H, maxX = -1, maxY = -1;
    for (int y = 0; y < H; y++)
      for (int x = 0; x < W; x++)
        if (px[y * stride + x * 4 + 3] > 8) {
          if (x < minX) minX = x; if (x > maxX) maxX = x;
          if (y < minY) minY = y; if (y > maxY) maxY = y;
        }
    if (maxX < 0) return null;
    int w = maxX - minX + 1, h = maxY - minY + 1;
    long solid = 0, lum = 0, lumN = 0;
    for (int y = minY; y <= maxY; y++)
      for (int x = minX; x <= maxX; x++) {
        int i = y * stride + x * 4;
        if (px[i + 3] > 200) {
          solid++;
          lum += (px[i + 2] * 2126 + px[i + 1] * 7152 + px[i] * 722) / 10000;
          lumN++;
        }
      }
    double fill = (double)solid / (w * h);
    double aspect = (double)w / h;
    double avgLum = lumN > 0 ? (double)lum / lumN / 255.0 : 0;
    int side = Math.Max(w, h);
    bool lowRes = side <= 64; // a 32/48 px icon: no bigger version exists
    bool tile = !lowRes && fill > 0.86 && aspect > 0.88 && aspect < 1.14;

    var outB = new Bitmap(CANVAS, CANVAS, PixelFormat.Format32bppArgb);
    float c = CANVAS / 2f;
    float R = CANVAS * SHAPE / 2f;
    using (var g = Hq(outB))
    using (var shape = Squircle(c, c, R)) {
      if (tile) {
        kind = "tile";
        float s = (2 * R + 2) / side; // a hair larger so the clip never shows a seam
        float dw = w * s, dh = h * s;
        using (var scaled = new Bitmap(CANVAS, CANVAS, PixelFormat.Format32bppArgb)) {
          using (var gs = Hq(scaled))
            gs.DrawImage(b, new RectangleF(c - dw / 2, c - dh / 2, dw, dh), new RectangleF(minX, minY, w, h), GraphicsUnit.Pixel);
          using (var tb = new TextureBrush(scaled, WrapMode.Clamp))
            g.FillPath(tb, shape);
        }
      } else {
        kind = "plate";
        // light plate for dark/colourful logos, dark plate for white ones
        bool dark = avgLum > 0.82;
        Color top = dark ? Color.FromArgb(255, 72, 72, 78) : Color.FromArgb(255, 255, 255, 255);
        Color bottom = dark ? Color.FromArgb(255, 36, 36, 40) : Color.FromArgb(255, 228, 228, 234);
        using (var lg = new LinearGradientBrush(new RectangleF(0, c - R, CANVAS, 2 * R), top, bottom, LinearGradientMode.Vertical))
          g.FillPath(lg, shape);
        float box = CANVAS * GLYPH;
        float s = box / side;
        if (lowRes) s = Math.Min(s, 2.5f); // blown up further it just turns to mush
        float dw = w * s, dh = h * s;
        g.DrawImage(b, new RectangleF(c - dw / 2, c - dh / 2, dw, dh), new RectangleF(minX, minY, w, h), GraphicsUnit.Pixel);
      }
      using (var pen = new Pen(Color.FromArgb(46, 0, 0, 0), 1.5f))
        g.DrawPath(pen, shape);
    }
    return outB;
  }
}
'@

function Write-Response($obj) {
  $json = ConvertTo-Json -InputObject $obj -Compress -Depth 8
  [Console]::Out.WriteLine($json)
  [Console]::Out.Flush()
}

function Get-AppList {
  $shell = New-Object -ComObject WScript.Shell
  $roots = @(
    (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'),
    (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs')
  )
  $byName = @{}
  foreach ($root in $roots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    Get-ChildItem -LiteralPath $root -Recurse -Filter *.lnk -ErrorAction SilentlyContinue | ForEach-Object {
      try {
        $target = $shell.CreateShortcut($_.FullName).TargetPath
        if (-not $byName.ContainsKey($_.BaseName)) { $byName[$_.BaseName] = @{ lnk = $_.FullName; target = $target } }
      } catch { }
    }
  }
  $list = New-Object System.Collections.ArrayList
  foreach ($a in (Get-StartApps)) {
    $m = $byName[$a.Name]
    $null = $list.Add([ordered]@{
      name   = $a.Name
      appId  = $a.AppID
      lnk    = if ($m) { $m.lnk } else { $null }
      target = if ($m) { $m.target } else { $null }
    })
  }
  return , $list.ToArray()
}

function Get-Description($path) {
  try {
    $v = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($path)
    if ($v.FileDescription -and $v.FileDescription.Trim()) { return $v.FileDescription.Trim() }
    if ($v.ProductName -and $v.ProductName.Trim()) { return $v.ProductName.Trim() }
  } catch { }
  return $null
}

Write-Response @{ ready = $true }

while ($true) {
  $line = [Console]::In.ReadLine()
  if ($null -eq $line) { break }
  if (-not $line.Trim()) { continue }
  $req = $null
  try {
    $req = ConvertFrom-Json -InputObject $line
    $a = $req.args
    $data = $null
    switch ($req.cmd) {
      'ping' { $data = 'pong' }
      'icons' {
        $done = New-Object System.Collections.ArrayList
        foreach ($it in $a.items) {
          $kind = $null
          try { $kind = [MdIcons]::Save([string]$it.src, [string]$it.out) } catch { }
          $null = $done.Add(@{ src = $it.src; ok = [bool]$kind; kind = $kind })
        }
        $data = $done.ToArray()
      }
      'apps' { $data = Get-AppList }
      'describe' {
        $res = @{}
        foreach ($p in $a.paths) { $res[[string]$p] = Get-Description $p }
        $data = $res
      }
      default { throw "unknown command: $($req.cmd)" }
    }
    Write-Response @{ id = $req.id; ok = $true; data = $data }
  } catch {
    $rid = if ($req) { $req.id } else { $null }
    Write-Response @{ id = $rid; ok = $false; error = $_.Exception.Message }
  }
}
