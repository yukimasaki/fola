// Build alongside src/plugins/profiles/*.cs with /main:ProfileTests, outside the shipping helper.
using System;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Collections.Generic;
using Map = System.Collections.Generic.Dictionary<string, object>;

class ProfileTests
{
    public static void Main(string[] args)
    {
        if (args.Length == 3 && args[0] == "--inherit-test")
        {
            Program.TestInheritance(args[1], args[2]);
            return;
        }
        if (args.Length == 2 && args[0] == "--check-editor-pipes")
        {
            Program.CheckEditorPipes(args[1]);
            return;
        }
        if (args.Length == 1)
        {
            if (Program.T("profile.cancel") != args[0]) throw new Exception("Wrong profile locale");
            return;
        }
        Program.CheckProfiles();
    }
}
static partial class Program
{
    static void CheckRatingArchive()
    {
        var source = Guid.NewGuid().ToString("N");
        var target = Guid.NewGuid().ToString("N");
        var config = new Map {
            {"enabled", new[] {RatingsKey}},
            {"values", new Map { {RatingsKey, new Map {
                {@"D:\Work", 5}, {@"D:\Work\写真😀.jpg", 4}, {@"D:\Work2\写真😀.jpg", 3},
                {@"\\old\share\file", 2}, {@"D:\", 1}
            }}, {"tags",new Map()} }}
        };
        Json(Path.Combine(Dir(source), "Labs", "data.json"), config);
        var zip = Path.Combine(root, "stars.fluttoprofile");
        var sections = new bool[RatingsSection+1];
        sections[RatingsSection] = true;
        var settings = new Map();
        using (var z = ZipFile.Open(zip, ZipArchiveMode.Create))
        {
            Put(z,"0/ratings.tsv", ExportRatings(source, settings));
            Put(z,"manifest.json",utf.GetBytes(js.Serialize(new Meta {Version=2, Sections=sections, Profiles={new Profile()}})));
        }
        Assert(true.Equals(settings["rating_plugin"]), "legacy rating enabled");
        using (var z = ZipFile.OpenRead(zip))
        {
            Assert(AvailableSections(js.Deserialize<Meta>(utf.GetString(Get(z,"manifest.json"))))[RatingsSection], "v2 rating section");
            var rows = ReadRatings(Get(z,"0/ratings.tsv"), @"d:\work => \\nas\media\写真
\\old\share => E:\
D:\ => F:\");
            Assert(rows.Count==5 && rows[@"\\nas\media\写真"]==5 && rows[@"\\nas\media\写真\写真😀.jpg"]==4 &&
                   rows[@"F:\Work2\写真😀.jpg"]==3 && rows[@"E:\file"]==2 && rows[@"F:\"]==1, "folder boundary, first rule, NAS, root");
            RestoreRatings(target, rows, delegate {});
            var snapshot = ExportRatings(target,new Map());
            Assert(ReadRatings(snapshot,"").OrderBy(x=>x.Key).SequenceEqual(rows.OrderBy(x=>x.Key)), "SQLite round trip");
            try { RestoreRatings(target,new Dictionary<string,int>(),delegate { throw new IOException(); }); }
            catch (IOException) {}
            Assert(snapshot.SequenceEqual(ExportRatings(target,new Map())), "rollback on failed profile write");
            foreach (var bad in new[] {"1\n6\tD:\\a\n","2\n1\tD:\\a\n","1\n2\trelative\n","2\n1\tD:\\a\n2\tE:\\a\n"})
            {
                bool rejected = false;
                try { ReadRatings(utf.GetBytes(bad),@"D:\ => E:\"); }
                catch (InvalidDataException) { rejected = true; }
                Assert(rejected, "reject invalid or conflicting ratings");
            }
            RestoreRatings(source, rows, delegate {});
            var values = (Map)RatingConfig(RatingDirectory(source))["values"];
            Assert(values.ContainsKey("tags") && !values.ContainsKey(RatingsKey), "preserve other metadata");
            RestoreRatings(target, new Dictionary<string,int>(), delegate {});
            Assert(ReadRatings(ExportRatings(target,new Map()),"").Count == 0, "explicit empty snapshot");
        }
    }

    static void Assert(bool pass, string name)
    {
        if (!pass) throw new Exception(name);
        Console.WriteLine("PASS " + name);
    }
    // Exercise the real redirected editor protocol in a separate process so
    // clearing the Win32 standard handles cannot affect the rest of the tests.
    public static void CheckEditorPipes(string folder)
    {
        root = folder;
        db = Path.Combine(root, "profiles.json");
        id = "main";
        Load();
        if (RunAction() != 0 || GetStdHandle(-10) != IntPtr.Zero || GetStdHandle(-11) != IntPtr.Zero)
            throw new Exception("Editor pipes left attached to child process startup");
    }

    static void TestEditorPipes()
    {
        var info = new System.Diagnostics.ProcessStartInfo(
            System.Windows.Forms.Application.ExecutablePath, "--check-editor-pipes \"" + root + "\"")
        {
            UseShellExecute = false, RedirectStandardInput = true, RedirectStandardOutput = true,
            CreateNoWindow = true
        };
        using (var child = System.Diagnostics.Process.Start(info))
        {
            child.StandardInput.WriteLine("{\"Action\":\"display\",\"Display\":1}");
            child.StandardInput.Close();
            Assert(child.WaitForExit(5000) && child.ExitCode == 0, "editor detaches standard handles");
        }
        Load();
        Assert(cat.Display == 1, "editor still reads commands after detaching");
    }

    public static void TestInheritance(string home, string profile)
    {
        root = home;
        db = Path.Combine(root, "profiles.json");
        id = profile;
        Inherit();
    }

    static void ConcurrentInheritance()
    {
        string key = Guid.NewGuid().ToString("N");
        cat.Items.Insert(1, new Profile { Id = key, Independent = true });
        Save();
        var path = Path.Combine(Dir(key), "settings.json");
        Directory.CreateDirectory(Dir(key));
        File.WriteAllText(path, "{\"masking\":{\"enabled\":true},\"custom\":42}");
        var info = new System.Diagnostics.ProcessStartInfo(
            System.Diagnostics.Process.GetCurrentProcess().MainModule.FileName,
            "--inherit-test \"" + root + "\" " + key) { UseShellExecute = false, CreateNoWindow = true };
        using (var a = System.Diagnostics.Process.Start(info))
        using (var b = System.Diagnostics.Process.Start(info))
            Assert(a.WaitForExit(10000) && b.WaitForExit(10000) && a.ExitCode == 0 && b.ExitCode == 0, "parallel inheritance");
        var settings = ReadSettings(key);
        Assert((int)settings["custom"] == 42 && (bool)((Map)settings["masking"])["startup_checked"], "preserve settings during inheritance");
        // A non-delete-sharing reader prevents even a same-content replacement.
        using (var reader = File.OpenRead(path))
        using (var c = System.Diagnostics.Process.Start(info))
            Assert(c.WaitForExit(10000) && c.ExitCode == 0, "skip unchanged profile writes");
        cat.Items.RemoveAt(1);
        Save();
    }

    static void RejectInvalid(Action action, string name)
    {
        try { action(); }
        catch (InvalidDataException) { return; }
        throw new Exception(name);
    }

    static void CheckBackupLimits(bool[] defaults, string original)
    {
        CheckArchiveLimits(512, 268435456);
        RejectInvalid(() => CheckArchiveLimits(513, 0), "entry limit");
        RejectInvalid(() => CheckArchiveLimits(1, 268435457), "expanded size limit");
        var meta = new Meta { Sections = defaults };
        // A manifest that claims a missing final profile must never replace a good backup.
        for (int i = 0; i < 65; i++)
            meta.Profiles.Add(new Profile());
        var tmp = original + ".tmp";
        using (var z = ZipFile.Open(tmp, ZipArchiveMode.Create))
            Put(z, "manifest.json", utf.GetBytes(js.Serialize(meta)));
        var before = File.ReadAllBytes(original);
        RejectInvalid(() => CommitArchive(tmp, original), "incomplete backup replaced the original");
        Assert(File.ReadAllBytes(original).SequenceEqual(before), "previous backup is intact");
        File.Delete(tmp);
        File.Copy(original, tmp);
        CommitArchive(tmp, original);
        Assert(!File.Exists(tmp) && File.ReadAllBytes(original).SequenceEqual(before), "valid backup committed");
    }

    static void CheckBatchRoundTrip(int count)
    {
        var previousRoot = root;
        var previousDb = db;
        try
        {
            root = Path.Combine(previousRoot, "batch-" + count);
            db = Path.Combine(root, "profiles.json");
            Directory.CreateDirectory(root);
            Load();
            var opts = new bool[labels.Length];
            opts[0] = opts[1] = opts[8] = true;
            for (int i = 0; i < count; i++)
            {
                var p = i == 0 ? current : new Profile { Id = Guid.NewGuid().ToString("N") };
                p.Name = "Batch " + i;
                if (i != 0) cat.Items.Insert(cat.Items.Count - 1, p);
                WriteSettings(p.Id, new Map { { "background_opacity", i } });
                Json(Path.Combine(Dir(p.Id), Files[8]), new { row = i });
            }
            var archive = Path.Combine(root, "all.fluttoprofile");
            ExportArchive(null, opts, archive);
            Load();
            using (var z = ZipFile.OpenRead(archive))
            {
                bool[] available;
                var meta = ReadManifest(z, out available);
                Assert(meta.Profiles.Count == count, "export count, excluding guest");
                RestoreProfiles(z, meta, available, opts, null, "");
            }
            Load();
            var restored = Normal().Skip(1).ToArray();
            Assert(restored.Length == count, "all profiles restored");
            for (int i = 0; i < count; i++)
            {
                var p = restored[i];
                Assert(p.Name == "Batch " + i && (int)ReadSettings(p.Id)["background_opacity"] == i,
                    "identity and settings round trip");
                var views = js.Deserialize<Map>(File.ReadAllText(Path.Combine(Dir(p.Id), Files[8])));
                Assert((int)views["row"] == i, "profile files round trip");
            }
            Console.WriteLine("PASS {0} profiles saved and restored, guest excluded", count);
        }
        finally
        {
            root = previousRoot;
            db = previousDb;
            Load();
        }
    }

    static void CheckWindowArchive(bool[] defaults)
    {
        var source = js.Deserialize<Map>(js.Serialize(new {
            glass_style = true, glass_strength = 56, tile_size_px = 36,
            hover_archive_pair = true, hover_sidebar = false,
            picker_places = new[] { "private" },
            session_windows = new object[] {
                new { tabs = new object[] { new { pinned = true, id = "A" }, new { id = "secret1" } }, active = 1 },
                new { tabs = new object[] { new { id = "secret2" } }, workspace = "secret" },
                new { tabs = new object[] { new { isark_locked = true, id = "B" }, new { id = "secret3" } } }
            }
        }));
        var target = js.Deserialize<Map>(js.Serialize(new {
            session_windows = new object[] {
                new { tabs = new object[] { new { pinned = true, id = "old" }, new { id = "keep" } }, active = 1 },
                new { tabs = new object[] { new { id = "keep2" } } }
            }
        }));
        var saved = new Map();
        CopyFields(source, saved, defaults, true);
        var data = js.Serialize(saved);
        Assert(!data.Contains("secret") && !data.Contains("private"), "pins only across windows");
        CopyFields(js.Deserialize<Map>(data), target, defaults, false);
        var windows = WindowsOf(target);
        Assert(windows.Length == 3 && (string)Tabs(windows[0])[0]["id"] == "A" &&
            (string)Tabs(windows[0])[1]["id"] == "keep" && (int)windows[0]["active"] == 1 &&
            (string)Tabs(windows[1])[0]["id"] == "keep2" && (string)Tabs(windows[2])[0]["id"] == "B",
            "partial restore replaces pins by window and keeps normal tabs");
        Assert((int)target["tile_size_px"] == 36 && (int)target["glass_strength"] == 56 &&
            (bool)target["glass_style"] && (bool)target["hover_archive_pair"] && !(bool)target["hover_sidebar"],
            "appearance and hover options round trip");
        var regular = new bool[defaults.Length];
        regular[9] = true;
        var onlyRegular = new Map();
        CopyFields(source, onlyRegular, regular, true);
        Assert(WindowsOf(onlyRegular).Length == 3 && !js.Serialize(onlyRegular).Contains("isark_locked"),
            "regular tabs only across windows");
        CopyFields(onlyRegular, target, regular, false);
        Assert(Tabs(WindowsOf(target)[2]).Length == 2 && !js.Serialize(target).Contains("keep"),
            "regular tabs restore without replacing pins");
        regular[4] = true;
        CopyFields(source, target, regular, false);
        Assert(js.Serialize(WindowsOf(target)) == js.Serialize(WindowsOf(source)), "complete session");
        CopyFields(new Map { { "session", windows[0] } }, target, regular, false);
        Assert(WindowsOf(target).Length == 1, "legacy session overrides existing windows");
    }

    public static void CheckProfiles()
    {
        root = Path.Combine(Path.GetTempPath(), "FluttoTests-" + Guid.NewGuid().ToString("N"));
        id = "main";
        db = Path.Combine(root, "profiles.json");
        exe = Path.Combine(root, "flutto.exe");
        Directory.CreateDirectory(root);
        try
        {
            Load();
            pid = Int32.MaxValue;
            Watch();
            Assert(!File.Exists(Live(id)), "watch skips an already exited parent");
            pid = System.Diagnostics.Process.GetCurrentProcess().Id;
            Watch();
            Assert(!File.Exists(Live(id)), "watch rejects an unrelated executable");
            Save();
            Load();
            Assert(Normal().Count() == 1 && current.Id == "main", "catalog");
            TestEditorPipes();
            ConcurrentInheritance();
            var sample = new {
                session = new { tabs = new object[]{ new {pinned=true,panes=new[]{@"D:\pinned"}},
                    new {panes=new[]{@"D:\sensitive"}}}, active=0 },
                history_files = new[]{"private"}, shortcuts = new { open = "ctrl-o" },
                favorites = new[]{@"D:\sample"}, hover_delay_ms=370, zip_cover="only",
                background_transparent=true, background_tolerance=23, background_edges=false
            };
            Json(Path.Combine(root,"settings.json"), sample);
            var s = ReadSettings(id);
            var sanitized = new Map();
            var defaults = Enumerable.Range(0,12).Select(i => i < 9).ToArray();
            CopyFields(s, sanitized, defaults, true);
            var duplicate = new Map();
            CopyFields(s, duplicate, defaults, false);
            Assert((string)duplicate["zip_cover"] == "only", "duplicate ZIP cover selection");
            Assert((bool)duplicate["background_transparent"] && !(bool)duplicate["background_edges"]
                && (int)duplicate["background_tolerance"] == 23, "background mask restored");
            var withoutImage = (bool[])defaults.Clone();
            withoutImage[7] = false;
            var keepImage = new Map { { "background_transparent", false } };
            CopyFields(s, keepImage, withoutImage, false);
            Assert(!(bool)keepImage["background_transparent"] && !keepImage.ContainsKey("background_tolerance"),
                "excluding the image keeps the destination mask");
            var withoutAppearance = (bool[])defaults.Clone();
            withoutAppearance[1] = false;
            var existing = new Map { { "zip_cover", "first" } };
            CopyFields(s, existing, withoutAppearance, false);
            CopyFields(new Map(), existing, defaults, false);
            Assert((string)existing["zip_cover"] == "first", "excluded appearance and legacy imports preserve ZIP cover selection");
            string data = js.Serialize(sanitized);
            Assert(data.Contains("pinned") && !data.Contains("sensitive") && !data.Contains("private"), "default privacy");
            Assert(!Initial().ContainsKey("session") && Initial().ContainsKey("shortcuts"), "inheritance");
            var mapped = (Map)Remap(js.DeserializeObject(data), @"D:\ => E:\", new HashSet<string>());
            Assert(js.Serialize(mapped).Contains(@"E:\\sample"), "remap");
            string zip = Path.Combine(root,"sample.fluttoprofile");
            using (var z = ZipFile.Open(zip,ZipArchiveMode.Create))
            {
                Put(z,"0/settings.json",utf.GetBytes(data));
                Put(z,"manifest.json",utf.GetBytes(js.Serialize(new Meta{Sections=defaults,Profiles={new Profile()}})));
            }
            using (var z = ZipFile.OpenRead(zip))
            {
                var meta = js.Deserialize<Meta>(utf.GetString(Get(z,"manifest.json")));
                var result = Initial();
                CopyFields(js.Deserialize<Map>(utf.GetString(Get(z,"0/settings.json"))),result,meta.Sections,false);
                Assert((string)result["zip_cover"] == "only", "ZIP cover archive round trip");
                Assert(js.Serialize(result).Contains("pinned") && meta.Profiles.Count==1, "archive round trip");
            }
            Assert(!AvailableSections(new Meta { Sections=defaults, Profiles={new Profile()} })[RatingsSection], "v1 has no ratings");
            CheckWindowArchive(defaults);
            CheckBackupLimits(defaults, zip);
            CheckBatchRoundTrip(64);
            CheckBatchRoundTrip(65);
            var demo=Initial();
            ConfigurePresentation(demo,root,true);
            foreach (var folder in new[] { root, "" }) {
                var startupDemo = Initial();
                ConfigurePresentation(startupDemo,folder,true);
                startupDemo = js.Deserialize<Map>(js.Serialize(startupDemo));
                var expected = folder == "" ? "home_page" : "folder";
                PreserveStartup(startupDemo,true);
                Assert(expected.Equals(startupDemo["start_location"]), "template startup");
                ((Map)startupDemo["masking"]).Remove("startup_checked");
                startupDemo["start_location"]="last_session";
                PreserveStartup(startupDemo,true);
                Assert(expected.Equals(startupDemo["start_location"]), "legacy template startup");
                startupDemo["start_location"]="last_session";
                PreserveStartup(startupDemo,true);
                Assert("last_session".Equals(startupDemo["start_location"]), "explicit session");
            }
            Assert(((string[])demo["favorites"]).Single()==root && true.Equals(demo["show_extensions"]) && false.Equals(demo["remember_folders"]) && false.Equals(demo["global_search"]), "presentation defaults");
            var clean=new Map();
            CopyFields(demo,clean,defaults,true);
            Assert(!clean.ContainsKey("masking"),"masking private by default");
            var masks=new bool[labels.Length];masks[13]=true;
            Assert(AvailableSections(new Meta{Version=3,Sections=masks,Profiles={new Profile()}})[13],"v3 masks");
            CopyFields(demo,clean,masks,true);
            Assert(clean.ContainsKey("masking"),"explicit export");
            CheckRatingArchive();
            var before = File.ReadAllBytes(Path.Combine(root,"settings.json"));
            Assert(Files[9]=="tab-history.json","tab history belongs to history export");
            var book = Path.Combine(root,Files[9]);
            var snapshot = new {manual=new[]{new {windows=new[]{new {tabs=new[]{new {panes=new[]{@"D:\work"}}}}}}}};
            var remapped=Remap(js.DeserializeObject(js.Serialize(snapshot)),@"D:\ => E:\",new HashSet<string>());
            Assert(js.Serialize(remapped).Contains(@"E:\\work"),"remap saved tabs");
            Json(book,snapshot);
            var raw=File.ReadAllBytes(book);
            Seal(id,true);
            Assert(!File.Exists(Path.Combine(root,"settings.json")) && File.Exists(Path.Combine(root,"settings.json.locked")), "lock");
            Assert(!File.Exists(book) && File.Exists(book+".locked"),"lock saved tabs");
            Seal(id,false);
            Assert(raw.SequenceEqual(File.ReadAllBytes(book)), "unlock saved tabs");
            Assert(before.SequenceEqual(File.ReadAllBytes(Path.Combine(root,"settings.json"))), "unlock");
            var key = Guid.NewGuid().ToString("N");
            Assert(!Initial().ContainsKey("favorites"), "new profiles use default folder tiles");
            WriteSettings(key, Initial());
            Assert(!ReadSettings(key).ContainsKey("session") && ReadSettings(id).ContainsKey("session"), "isolation");
            bool rejected=false;
            try{Dir("../bad");}catch(InvalidDataException){rejected=true;}
            Assert(rejected, "invalid identifier");
        }
        finally { Directory.Delete(root,true); }
    }
}
