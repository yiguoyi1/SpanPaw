// In-process Windows WIC reference for the synthetic fixtures. No network or OS thumbnail cache.
using System;
using System.IO;
using System.Diagnostics;
using System.Globalization;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Threading.Tasks;
using System.Text;
class ImageReference
{
    static string root;
    static string FilePath(string name) {
        if (Path.GetFileName(name) != name || name.Length < 1 || name.Contains(":") || name.Contains(".."))
            throw new ArgumentException("Fixture name");
        return Path.Combine(root, name);
    }
    static string Info(string name) {
        using (Stream s=File.OpenRead(FilePath(name))) {
            var b=BitmapDecoder.Create(s, BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreImageCache, BitmapCacheOption.None);
            return b.Frames[0].PixelWidth+"x"+b.Frames[0].PixelHeight;
        }
    }
    static string Batch(int n,int workers) {
        string[] a=new string[n];
        Parallel.For(0,n,new ParallelOptions{MaxDegreeOfParallelism=workers},i => a[i]=Info("img-"+i+".jpg"));
        return String.Join(",",a);
    }
    static byte[] Resize(string file,int edge,bool jpg,int quality,bool full) {
        BitmapSource b;
        using(Stream source=File.OpenRead(FilePath(file))) {
            var image=new BitmapImage();
            image.BeginInit();
            image.CacheOption=BitmapCacheOption.OnLoad;
            // A fresh StreamSource without a URI is used on every call.
            image.CreateOptions=BitmapCreateOptions.IgnoreColorProfile;
            image.StreamSource=source;
            if (!full) image.DecodePixelWidth=edge;
            image.EndInit();
            image.Freeze();
            b=image;
            if (full) {
                double scale=(double)edge / image.PixelWidth;
                b=new TransformedBitmap(image,new ScaleTransform(scale,scale));
            }
            if (b.PixelWidth!=edge) throw new Exception("Input must be a landscape image.");
            if (jpg) b=new FormatConvertedBitmap(b,PixelFormats.Bgr24,null,0);
            using(var mem=new MemoryStream()) {
                BitmapEncoder enc=jpg?(BitmapEncoder)new JpegBitmapEncoder{QualityLevel=quality}:new PngBitmapEncoder();
                enc.Frames.Add(BitmapFrame.Create(b,null,null,null));
                enc.Save(mem);
                return mem.ToArray();
            }
        }
    }
    static string Run(string[] argv) {
        string op=argv[0],file=argv[1];
        if (op=="dim")return Info(file);
        if (op=="batch")return Batch(int.Parse(file),int.Parse(argv[2]));
        if (op=="ping")return "ok";
        byte[] bytes;
        if (op=="raw")bytes=File.ReadAllBytes(FilePath(file));
        else bytes=Resize(file,int.Parse(argv[2]),file.EndsWith(".jpg"),int.Parse(argv[3]),op=="full");
        return Convert.ToBase64String(bytes);
    }
    [STAThread]
    static void Main() {
        root=Path.GetFullPath(".");
        string line;
        while((line=Console.ReadLine())!=null) {
            try {
                var p=line.Split(' ');
                var watch=Stopwatch.StartNew();
                var value=Run(p);
                watch.Stop();
                Console.WriteLine(watch.Elapsed.TotalMilliseconds.ToString("F6",CultureInfo.InvariantCulture)+" "+value);
            } catch (Exception e) {
                Console.WriteLine("ERR "+e.GetType().Name+" "+e.Message.Replace("\n"," "));
            }
        }
    }
}
