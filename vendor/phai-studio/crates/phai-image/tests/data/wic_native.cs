// WIC's own JPEG XR encoder and decoder through COM, for the kinds WPF does not take (half,
// fixed point, RGBE, n channels): make_jxr_hdr.ps1 loads it. Only the methods used are real; the
// others hold their places in each interface's table.
using System;
using System.Runtime.InteropServices;

namespace PhaiWic {
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
public struct PROPBAG2 { public uint dwType; public ushort vt; public ushort cfType; public uint dwHint; [MarshalAs(UnmanagedType.LPWStr)] public string pstrName; public Guid clsid; }

[ComImport, Guid("22F55882-280B-11d0-A8A9-00A0C90C2004"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IPropertyBag2 {
  void Read();
  void Write(uint c, [MarshalAs(UnmanagedType.LPArray)] PROPBAG2[] bag, [MarshalAs(UnmanagedType.LPArray, ArraySubType = UnmanagedType.Struct)] object[] values);
}
[ComImport, Guid("135FF860-22B7-4ddf-B0F6-218F4F299A43"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICStream {
  void Read(); void Write(); void Seek(); void SetSize(); void CopyTo(); void Commit(); void Revert(); void LockRegion(); void UnlockRegion(); void Stat(); void Clone();
  void InitializeFromIStream();
  void InitializeFromFilename([MarshalAs(UnmanagedType.LPWStr)] string name, uint access);
}
[ComImport, Guid("00000105-a8f2-4877-ba0a-fd2b6645fb94"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICBitmapFrameEncode {
  void Initialize(IPropertyBag2 opts);
  void SetSize(uint w, uint h);
  void SetResolution(double x, double y);
  void SetPixelFormat(ref Guid fmt);
  void SetColorContexts(); void SetPalette(); void SetThumbnail();
  void WritePixels(uint lines, uint stride, uint size, [MarshalAs(UnmanagedType.LPArray)] byte[] px);
  void WriteSource();
  void Commit();
}
[ComImport, Guid("00000103-a8f2-4877-ba0a-fd2b6645fb94"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICBitmapEncoder {
  void Initialize(IWICStream s, uint cache);
  void GetContainerFormat(); void GetEncoderInfo(); void SetColorContexts(); void SetPalette(); void SetThumbnail(); void SetPreview();
  void CreateNewFrame(out IWICBitmapFrameEncode frame, out IPropertyBag2 opts);
  void Commit();
}
[ComImport, Guid("00000120-a8f2-4877-ba0a-fd2b6645fb94"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICBitmapSource {
  void GetSize(out uint w, out uint h);
  void GetPixelFormat(out Guid fmt);
  void GetResolution(); void CopyPalette();
  void CopyPixels(IntPtr rect, uint stride, uint size, [MarshalAs(UnmanagedType.LPArray)] byte[] px);
}
[ComImport, Guid("3B16811B-6A43-4ec9-A813-3D930C13B940"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICBitmapFrameDecode {
  void GetSize(out uint w, out uint h);
  void GetPixelFormat(out Guid fmt);
  void GetResolution(); void CopyPalette();
  void CopyPixels(IntPtr rect, uint stride, uint size, [MarshalAs(UnmanagedType.LPArray)] byte[] px);
}
[ComImport, Guid("9EDDE9E7-8DEE-47ea-99DF-E6FAF2ED44BF"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICBitmapDecoder {
  void QueryCapability(); void Initialize(); void GetContainerFormat(); void GetDecoderInfo(); void CopyPalette(); void GetMetadataQueryReader(); void GetPreview(); void GetColorContexts(); void GetThumbnail(); void GetFrameCount();
  void GetFrame(uint i, out IWICBitmapFrameDecode frame);
}
[ComImport, Guid("00000301-a8f2-4877-ba0a-fd2b6645fb94"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICFormatConverter {
  void GetSize(out uint w, out uint h);
  void GetPixelFormat(out Guid fmt);
  void GetResolution(); void CopyPalette();
  void CopyPixels(IntPtr rect, uint stride, uint size, [MarshalAs(UnmanagedType.LPArray)] byte[] px);
  void Initialize(IWICBitmapFrameDecode src, ref Guid dst, int dither, IntPtr palette, double alpha, int paletteType);
}
[ComImport, Guid("ec5ec8a9-c395-4314-9c77-54d7a935ff70"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IWICImagingFactory {
  void CreateDecoderFromFilename([MarshalAs(UnmanagedType.LPWStr)] string name, IntPtr vendor, uint access, int options, out IWICBitmapDecoder dec);
  void CreateDecoderFromStream(); void CreateDecoderFromFileHandle(); void CreateComponentInfo(); void CreateDecoder();
  void CreateEncoder(ref Guid container, IntPtr vendor, out IWICBitmapEncoder enc);
  void CreatePalette();
  void CreateFormatConverter(out IWICFormatConverter conv);
  void CreateBitmapScaler(); void CreateBitmapClipper(); void CreateBitmapFlipRotator();
  void CreateStream(out IWICStream s);
}

public static class Wic {
  static IWICImagingFactory F() { return (IWICImagingFactory)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("cacaf262-9370-4615-a13b-9f5539da4c0a"))); }
  public static Guid Pf(int last) { return new Guid(string.Format("6fddc324-4e03-4bfe-b185-3d77768dc9{0:x2}", last)); }
  // opts: names and values (float or bool or byte)
  public static void Encode(string path, int w, int h, int pfLast, byte[] px, string[] names, object[] values) {
    var f = F();
    IWICStream s; f.CreateStream(out s);
    s.InitializeFromFilename(path, 0x40000000);
    var wmp = new Guid("57a37caa-367a-4540-916b-f183c5093a4b");
    IWICBitmapEncoder e; f.CreateEncoder(ref wmp, IntPtr.Zero, out e);
    e.Initialize(s, 2);
    IWICBitmapFrameEncode fr; IPropertyBag2 bag; e.CreateNewFrame(out fr, out bag);
    if (names.Length > 0) {
      var pb = new PROPBAG2[names.Length];
      for (int i = 0; i < names.Length; i++) { pb[i].pstrName = names[i]; }
      bag.Write((uint)names.Length, pb, values);
    }
    fr.Initialize(bag);
    fr.SetSize((uint)w, (uint)h);
    fr.SetResolution(96, 96);
    var want = Pf(pfLast); var asked = want;
    fr.SetPixelFormat(ref want);
    if (want != asked) throw new Exception("the encoder wants " + want);
    uint stride = (uint)(px.Length / h);
    fr.WritePixels((uint)h, stride, (uint)px.Length, px);
    fr.Commit(); e.Commit();
    Marshal.ReleaseComObject(fr); Marshal.ReleaseComObject(bag); Marshal.ReleaseComObject(e); Marshal.ReleaseComObject(s); Marshal.ReleaseComObject(f);
  }
  // the first frame's pixels in its own format (raw) or converted to the format named
  public static byte[] Decode(string path, int toLast, out int w, out int h, out string fmt) {
    var f = F();
    IWICBitmapDecoder d; f.CreateDecoderFromFilename(path, IntPtr.Zero, 0x80000000, 1, out d);
    IWICBitmapFrameDecode fr; d.GetFrame(0, out fr);
    uint uw, uh; fr.GetSize(out uw, out uh); w = (int)uw; h = (int)uh;
    Guid g; fr.GetPixelFormat(out g); fmt = g.ToString();
    if (toLast < 0) {
      int bpp = BitsOf(g.ToByteArray()[15]);
      uint stride = (uint)((w * bpp + 7) / 8);
      var px = new byte[stride * h]; fr.CopyPixels(IntPtr.Zero, stride, (uint)px.Length, px); Marshal.ReleaseComObject(fr); Marshal.ReleaseComObject(d); return px;
    }
    IWICFormatConverter c; f.CreateFormatConverter(out c);
    var to = Pf(toLast);
    c.Initialize(fr, ref to, 0, IntPtr.Zero, 0, 0);
    int b2 = BitsOf((byte)toLast);
    uint st = (uint)(w * b2 / 8);
    var o = new byte[st * h]; c.CopyPixels(IntPtr.Zero, st, (uint)o.Length, o); Marshal.ReleaseComObject(c); Marshal.ReleaseComObject(fr); Marshal.ReleaseComObject(d); return o;
  }
  public static int BitsOf(byte last) {
    switch (last) {
      case 0x3e: case 0x13: return 16;
      case 0x3f: case 0x11: case 0x3d: case 0x0f: return 32;
      case 0x3b: case 0x12: return 48;
      case 0x3a: case 0x1d: case 0x40: case 0x42: return 64;
      case 0x18: return 96;
      case 0x19: case 0x1a: case 0x1b: case 0x1e: case 0x41: return 128;
      case 0x0c: case 0x20: return 24;
      case 0x21: case 0x2e: return 32;
      case 0x22: case 0x2f: return 40;
      case 0x25: return 64; case 0x33: return 72;
    }
    throw new Exception("bits of " + last);
  }
}
}
namespace PhaiWic {
public static class Hdr {
  // the photo's linear (scRGB) RGBA made brighter left to right (a quarter to 3.75 times),
  // its top rows negative (scRGB allows it), alpha a ramp downwards
  public static float[] Make(float[] src, int w, int h) {
    var o = new float[w * h * 4];
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
      int i = (y * w + x) * 4;
      float g = 0.25f + 3.5f * x / (w - 1);
      if (y < 3) g = -g * 0.5f;
      for (int c = 0; c < 3; c++) o[i + c] = src[i + c] * g;
      o[i + 3] = 0.2f + 0.8f * y / (h - 1);
    }
    return o;
  }
  static ushort Half(float f) {
    uint b = BitConverter.ToUInt32(BitConverter.GetBytes(f), 0);
    uint s = (b >> 16) & 0x8000; int e = (int)((b >> 23) & 0xff) - 127 + 15; uint m = b & 0x7fffff;
    if (e >= 31) return (ushort)(s | 0x7c00);
    if (e <= 0) { if (e < -10) return (ushort)s; m |= 0x800000; int sh = 14 - e; uint hm = m >> sh; uint rem = m & ((1u << sh) - 1); uint half = 1u << (sh - 1); if (rem > half || (rem == half && (hm & 1) != 0)) hm++; return (ushort)(s | hm); }
    uint h2 = (uint)(e << 10) | (m >> 13); uint r = m & 0x1fff;
    if (r > 0x1000 || (r == 0x1000 && (h2 & 1) != 0)) h2++;
    return (ushort)(s | h2);
  }
  // pixels in the WIC format named by its GUID's last byte: channels, kind (h half, f float,
  // s fixed 16 bits s2.13, i fixed 32 bits s7.24, e RGBE), premultiplied
  // n components of 8 bits from the photo's sRGB bytes (R, G, B, then 255 less each), the last
  // one its alpha ramp when `alpha`
  public static byte[] Channels(byte[] rgba, int w, int h, int n, bool alpha) {
    var o = new byte[w * h * n];
    for (int i = 0; i < w * h; i++) for (int c = 0; c < n; c++) {
      byte v = rgba[i * 4 + c % 3];
      if (alpha && c == n - 1) v = (byte)(51 + 204 * (i / w) / (h - 1));
      else if (c >= 3) v = (byte)(255 - v);
      o[i * n + c] = v;
    }
    return o;
  }
  public static byte[] Pack(float[] p, int w, int h, int last) {
    string kind; int ch; bool pre = false, alpha;
    switch (last) {
      case 0x3a: kind = "h"; ch = 4; break; case 0x3b: kind = "h"; ch = 3; break; case 0x42: kind = "h"; ch = -4; break; case 0x3e: kind = "h"; ch = 1; break;
      case 0x19: kind = "f"; ch = 4; break; case 0x1a: kind = "f"; ch = 4; pre = true; break; case 0x1b: kind = "f"; ch = -4; break; case 0x11: kind = "f"; ch = 1; break;
      case 0x1d: kind = "s"; ch = 4; break; case 0x12: kind = "s"; ch = 3; break; case 0x40: kind = "s"; ch = -4; break; case 0x13: kind = "s"; ch = 1; break;
      case 0x1e: kind = "i"; ch = 4; break; case 0x18: kind = "i"; ch = 3; break; case 0x41: kind = "i"; ch = -4; break; case 0x3f: kind = "i"; ch = 1; break;
      case 0x3d: kind = "e"; ch = 3; break;
      default: throw new Exception("kind " + last);
    }
    alpha = ch == 4; int slots = Math.Abs(ch);
    var ms = new System.IO.MemoryStream(); var bw = new System.IO.BinaryWriter(ms);
    for (int i = 0; i < w * h; i++) {
      float a = p[i * 4 + 3];
      if (kind == "e") {
        float r = Math.Max(p[i*4], 0), g = Math.Max(p[i*4+1], 0), b = Math.Max(p[i*4+2], 0); float v = Math.Max(r, Math.Max(g, b));
        if (v < 1e-32) { bw.Write(0); continue; }
        int ex = (int)Math.Floor(Math.Log(v, 2)) + 1; double sc = 256.0 / Math.Pow(2, ex);
        bw.Write((byte)Math.Min(255, (int)(r * sc))); bw.Write((byte)Math.Min(255, (int)(g * sc))); bw.Write((byte)Math.Min(255, (int)(b * sc))); bw.Write((byte)(ex + 128));
        continue;
      }
      for (int c = 0; c < slots; c++) {
        float v;
        if (slots == 1) v = 0.2126f * p[i*4] + 0.7152f * p[i*4+1] + 0.0722f * p[i*4+2];
        else if (c == 3) v = alpha ? a : 0;
        else v = p[i * 4 + c] * (pre ? a : 1);
        if (kind == "h") bw.Write(Half(v));
        else if (kind == "f") bw.Write(v);
        else if (kind == "s") bw.Write((short)Math.Max(-32768, Math.Min(32767, Math.Round(v * 8192))));
        else bw.Write((int)Math.Round(v * 16777216.0));
      }
    }
    return ms.ToArray();
  }
}
}
