# Генерирует assets/app-icon.png (256 px) и многоразмерный assets/arronax-colour.ico.
# Запуск из корня проекта: powershell -NoProfile -ExecutionPolicy Bypass -File tools/make-icon.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$code = @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;

public static class IconBuilder {
    static GraphicsPath RoundRect(RectangleF r, float radius) {
        float d = radius * 2;
        var p = new GraphicsPath();
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }

    static Bitmap Draw(int s) {
        var bmp = new Bitmap(s, s, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp)) {
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.PixelOffsetMode = PixelOffsetMode.HighQuality;
            g.Clear(Color.Transparent);
            float m = s * 0.055f;
            var bg = new RectangleF(m, m, s - 2 * m, s - 2 * m);
            using (var path = RoundRect(bg, s * 0.215f))
            using (var brush = new LinearGradientBrush(new PointF(0, 0), new PointF(s * 0.25f, s), Color.FromArgb(255, 40, 46, 66), Color.FromArgb(255, 17, 20, 30))) {
                g.FillPath(brush, path);
            }
            using (var path = RoundRect(bg, s * 0.215f))
            using (var pen = new Pen(Color.FromArgb(46, 255, 255, 255), Math.Max(1f, s * 0.012f))) {
                g.DrawPath(pen, path);
            }
            // Три скруглённые полосы как в логотипе приложения: коралл, персик, мята.
            float bw = s * 0.175f, gap = s * 0.062f;
            float total = bw * 3 + gap * 2;
            float x0 = (s - total) / 2f;
            float bottom = s * 0.735f;
            Color[] colors = { Color.FromArgb(255, 255, 146, 123), Color.FromArgb(255, 255, 224, 162), Color.FromArgb(255, 171, 235, 210) };
            float[] heights = { 0.39f, 0.535f, 0.39f };
            for (int i = 0; i < 3; i++) {
                float x = x0 + i * (bw + gap);
                float h = s * heights[i];
                var r = new RectangleF(x, bottom - h, bw, h);
                using (var path = RoundRect(r, bw / 2f))
                using (var brush = new LinearGradientBrush(new PointF(x, bottom - h), new PointF(x + bw, bottom), Color.White, colors[i])) {
                    // Лёгкий градиент к более насыщенному низу.
                    var blend = new ColorBlend(3);
                    blend.Colors = new[] { Color.FromArgb(255, Math.Min(255, colors[i].R + 12), Math.Min(255, colors[i].G + 16), Math.Min(255, colors[i].B + 14)), colors[i], Color.FromArgb(255, Math.Max(0, colors[i].R - 14), Math.Max(0, colors[i].G - 18), Math.Max(0, colors[i].B - 14)) };
                    blend.Positions = new[] { 0f, 0.55f, 1f };
                    brush.InterpolationColors = blend;
                    g.FillPath(brush, path);
                }
            }
        }
        return bmp;
    }

    public static void Build(string icoPath, string pngPath) {
        int[] sizes = { 16, 24, 32, 48, 64, 128, 256 };
        var blobs = new List<byte[]>();
        foreach (int s in sizes) {
            using (var bmp = Draw(s)) {
                if (s == 256) bmp.Save(pngPath, ImageFormat.Png);
                using (var ms = new MemoryStream()) {
                    bmp.Save(ms, ImageFormat.Png);
                    blobs.Add(ms.ToArray());
                }
            }
        }
        using (var fs = new FileStream(icoPath, FileMode.Create))
        using (var w = new BinaryWriter(fs)) {
            w.Write((short)0); w.Write((short)1); w.Write((short)sizes.Length);
            int offset = 6 + 16 * sizes.Length;
            for (int i = 0; i < sizes.Length; i++) {
                int s = sizes[i];
                w.Write((byte)(s >= 256 ? 0 : s));
                w.Write((byte)(s >= 256 ? 0 : s));
                w.Write((byte)0); w.Write((byte)0);
                w.Write((short)1); w.Write((short)32);
                w.Write(blobs[i].Length); w.Write(offset);
                offset += blobs[i].Length;
            }
            foreach (var b in blobs) w.Write(b);
        }
    }
}
'@
Add-Type -TypeDefinition $code -ReferencedAssemblies System.Drawing
$root = Split-Path -Parent $PSScriptRoot
[IconBuilder]::Build((Join-Path $root 'assets\arronax-colour.ico'), (Join-Path $root 'assets\app-icon.png'))
Get-Item (Join-Path $root 'assets\arronax-colour.ico'), (Join-Path $root 'assets\app-icon.png') | Select-Object Name, Length
