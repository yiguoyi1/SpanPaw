using System;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Xml;
using System.Windows.Media.Imaging;

public static class SpanPawReference {
    public static int CountParagraphs(string path) {
        const string ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        using (ZipArchive archive = ZipFile.OpenRead(path))
        using (Stream part = archive.GetEntry("word/document.xml").Open())
        using (XmlReader xml = XmlReader.Create(part, new XmlReaderSettings { DtdProcessing = DtdProcessing.Prohibit })) {
            int matches = 0;
            var value = new StringBuilder();
            while (xml.Read()) {
                if (xml.NamespaceURI != ns) continue;
                if (xml.LocalName == "t" && xml.NodeType == XmlNodeType.Element) {
                    value.Append(xml.ReadString());
                } else if (xml.LocalName == "p" && xml.NodeType == XmlNodeType.EndElement) {
                    if (value.ToString().Contains("record 101")) matches++;
                    value.Clear();
                }
            }
            return matches;
        }
    }

    public static string Dimensions(string path) {
        using (Stream input = File.OpenRead(path)) {
            var decoder = BitmapDecoder.Create(input,
                BitmapCreateOptions.DelayCreation | BitmapCreateOptions.IgnoreImageCache,
                BitmapCacheOption.None);
            return decoder.Frames[0].PixelWidth + "x" + decoder.Frames[0].PixelHeight;
        }
    }

    public static string[] Batch(string[] paths, int workers) {
        string[] result = new string[paths.Length];
        if (workers > 1) {
            var settings = new System.Threading.Tasks.ParallelOptions { MaxDegreeOfParallelism = workers };
            System.Threading.Tasks.Parallel.For(0, paths.Length, settings,
                j => { result[j] = Dimensions(paths[j]); });
        } else {
            for (int j = 0; j < paths.Length; ++j) result[j] = Dimensions(paths[j]);
        }
        return result;
    }

    // Execute each operation once before timing to exclude compilation and JIT.
    public static void Main(string[] args) {
        int rounds = int.Parse(args[0]);
        var watch = new System.Diagnostics.Stopwatch();
        var paths = new string[40];
        for (int j = 0; j < paths.Length; ++j) paths[j] = "img-" + j + ".jpg";
        for (int i = 0; i <= rounds; i++) {
            watch.Restart();
            int matches = CountParagraphs("long.docx");
            watch.Stop();
            double docx = watch.Elapsed.TotalMilliseconds;
            watch.Restart();
            string size = Dimensions("preview.jpg");
            watch.Stop();
            double jpeg = watch.Elapsed.TotalMilliseconds;
            watch.Restart();
            var batch = Batch(paths, 1);
            watch.Stop();
            double serial = watch.Elapsed.TotalMilliseconds;
            watch.Restart();
            var threaded = Batch(paths, 4);
            watch.Stop();
            double parallel = watch.Elapsed.TotalMilliseconds;
            watch.Restart();
            var wide = Batch(paths, 8);
            watch.Stop();
            double eight = watch.Elapsed.TotalMilliseconds;
            for (int j = 0; j < paths.Length; ++j) {
                string expected = (640 + j) + "x" + (360 + j);
                if (batch[j] != expected || threaded[j] != expected || wide[j] != expected) throw new InvalidDataException("Batch mismatch");
            }
            if (matches != 11 || size != "640x360") throw new InvalidDataException("Reference mismatch");
            if (i > 0) Console.WriteLine(string.Format(System.Globalization.CultureInfo.InvariantCulture,
                "{0:F6} {1:F6} {2:F6} {3:F6} {4:F6}", docx, jpeg, serial, parallel, eight));
        }
    }
}
