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
        try { Program.CheckArchiveCoverage(); }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.Message);
            Environment.ExitCode = 1;
            return;
        }
        Program.CheckProfiles();
    }
}
static partial class Program
{
    static Dictionary<string,int> ReadRatings(byte[] bytes, string rules)
    {
        var plan = new Transfer(rules);
        var result = ReadRatings(bytes, plan);
        if (plan.Blocked) throw new InvalidDataException(T("profile.rating_collision"));
        return result;
    }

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
                var rules = new Map { { @"\\offline\share\item"+i, new { markers=0, hidden=false, descendants=true } } };
                Json(Path.Combine(Dir(p.Id), Files[8]), new { row = i, version=1, folders=new object[0], options=rules });
            }
            var archive = Path.Combine(root, "all.fluttoprofile");
            ExportArchive(null, opts, archive);
            Load();
            using (var z = ZipFile.OpenRead(archive))
            {
                bool[] available;
                var meta = ReadManifest(z, out available);
                Assert(meta.Profiles.Count == count, "export count, excluding guest");
                RestoreProfiles(z, meta, available, opts, null, "", false, message => true);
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
                var rule=(Map)((Map)views["options"])[@"\\offline\share\item"+i];
                Assert((int)rule["markers"]==0 && !(bool)rule["hidden"] && (bool)rule["descendants"], "folder overrides");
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

    static void CheckTransfers()
    {
        var oldRoot = root;
        var oldDb = db;
        try
        {
            root = Path.Combine(root, "migration");
            db = Path.Combine(root, "profiles.json");
            Directory.CreateDirectory(root);
            Load();
            Save();
            var full = Preset(false);
            var move = Preset(true);
            Assert(full.Length == 14 && full.All(v => v) && move.Take(8).All(v => v) &&
                !move.Skip(8).Any(v => v), "preset defaults for all fourteen sections");
            for (int bits = 0; bits < 1 << labels.Length; bits++)
            {
                var user = Enumerable.Range(0, labels.Length).Select(i => (bits & (1 << i)) != 0).ToArray();
                var meta = new Meta { Version = user[13] ? 3 : user[12] ? 2 : 1, Purpose = "move",
                    Sections = user.Take(user[13] ? 14 : user[12] ? 13 : 12).ToArray(), Profiles = { new Profile() } };
                var available = AvailableSections(meta);
                if (!InitialSections(meta, available).SequenceEqual(user) ||
                    !Preset(true, available).SequenceEqual(user.Select((v, i) => v && i < 8)))
                    throw new Exception("changed user selection " + bits);
            }
            Assert(true, "16,384 combinations, including explicit opt-in on move");
            Assert(!InitialSections(new Meta(), full)[13] && !InitialSections(new Meta(), full)[9]
                && InitialSections(new Meta(), full)[12], "legacy defaults preserved");
            var source = new Dictionary<string,string> { {"Documents", @"C:\Users\old\Documents"},
                {"Pictures", @"C:\Users\old\Documents\Images"}, {"Desktop", @"D:\old"} };
            var target = new Dictionary<string,string> { {"Documents", @"E:\OneDrive\Docs"},
                {"Pictures", @"F:\Photos"}, {"Desktop", @"C:\New\Desktop"} };
            var map = new Transfer(@"C:\Users\old\Documents\Manual => D:\priority", source, target);
            Assert(map.MapPath(@"C:\Users\old\Documents\Manual\Doc") == @"D:\priority\Doc" &&
                map.MapPath(@"c:/Users/old/Documents/Images/旅行") == @"F:\Photos\旅行" &&
                map.MapPath(@"C:\Users\old\Documents\写真") == @"E:\OneDrive\Docs\写真" &&
                map.MapPath(@"D:\older") == @"D:\older" &&
                map.MapPath(@"C:\Users\other\Documents") == @"C:\Users\other\Documents", "manual precedence, longest known folder, redirected, unknown and boundary");
            var duplicate = new Dictionary<string,string>(source) { {"Videos", @"D:\old"} };
            Assert(new Transfer("",duplicate,target).MapPath(@"D:\old") == @"D:\old","ambiguous known root unchanged");
            var info = new SourceInfo(source);
            info.Observe(new Map { { @"D:\old\photos", true }, { "a", new[] { "unchanged" } } });
            var captured = new Meta();
            info.Complete(captured);
            Assert(captured.Known.Count == 1 && captured.Known.ContainsKey("Desktop"), "manifest metadata only for selected paths");
            RejectInvalid(() => new Transfer("old => new"), "relative rules");
            var from = new Dictionary<string,string> { { @"F:\","USB" }, { @"D:\","Photos" } };
            var to = new Dictionary<string,string> { { @"G:\","USB" }, { @"H:\","usb" }, { @"E:\","Photos" } };
            Assert(DriveHints(from,to).SequenceEqual(new[]{@"D:\ => E:\"}), "suggestions exclude duplicate volume labels");
            from[@"K:\"]="PHOTOS";
            Assert(!DriveHints(from,to).Any(), "ambiguous source drives ignored");
            var network = new Transfer("");
            for (int i = 0; i < 30000; i++) network.MapPath(@"\\offline\share\path" + i);
            int probes = 0;
            var timer = System.Diagnostics.Stopwatch.StartNew();
            var status = network.Preview(p => {probes++; return true;});
            Console.WriteLine("METRIC unc_ms={0:F2} probes={1}",timer.Elapsed.TotalMilliseconds,probes);
            Assert(probes == 0 && status.Contains("30000"), "30k UNC paths are preserved without probing");
            var slow = new Transfer("");
            slow.MapPath(@"C:\test\slow");
            timer.Restart();
            status = slow.Preview(p => {System.Threading.Thread.Sleep(1200);return false;});
            Assert(timer.ElapsedMilliseconds < 900 && status.Contains(T("profile.unchecked").Replace("#n","1")), "stalled path bounded, reported as unverified");
            var repeated = new Transfer("");
            for (int i=0;i<30000;i++) repeated.MapPath(i%2==0 ? @"c:\Fake\same" : "C:/fake/SAME/");
            probes=0;
            status = repeated.Preview(p => {probes++;return false;});
            Assert(probes==1 && status.Contains(T("profile.missing").Replace("#n","1")), "case/slash equivalent paths checked once");
            var checks = new Transfer("");
            for (int i=0;i<30000;i++) checks.MapPath(@"C:\Fake\path"+i);
            probes=0;
            checks.Preview(p => {probes++;return true;});
            Assert(probes==96,"bounded local probes for 30k unique paths");
            var combo=new Transfer("D:\\photos => E:\\Pics\nF:\\ => E:\\Pics");
            combo.CheckFolders(js.Deserialize<Map>(js.Serialize(new {folders=new []{new {path=@"D:\photos\A"}, new {path="F:/a/"}}})));
            Assert(combo.Blocked,"array collisions blocked");
            var both = new Transfer("D:\\ => E:\\");
            both.CheckFolders(js.Deserialize<Map>(js.Serialize(new {options=new Map{{@"D:\same",new Map()}},folders=new []{new {path=@"E:\same"}}})));
            Assert(both.Blocked,"cross-store collision");
            TestTransferCompatibility();
            TestMigrationFiles();
            TestBulkPaths();
            TestCompactViews();
        }
        finally { root=oldRoot;db=oldDb;Load(); }
    }

    static void TestTransferCompatibility()
    {
        var input=new Map{{"favorites",new[]{@"D:\Projects", @"E:\projects\"}}};
        var detect=new Transfer(@"D:\ => E:\");
        detect.CheckFavorites(input);
        Assert(detect.Blocked && detect.Preview().Contains(@"D:\Projects"),"convergent favorites listed before import");
        var hints = new Dictionary<string,string>{{@"E:\","Work"}};
        Assert(!DriveHints(hints,hints).Any() && !DriveHints(hints,new Dictionary<string,string>()).Any(),
            "unmatched and unchanged disks need no rule");
        var names=KnownFolders();
        Assert(names.ContainsKey("Desktop") && names.ContainsKey("Downloads"), "Windows known folders without a disk check");
        var key = names["Desktop"];
        var old = @"C:\ExampleUserPF\Desktop";
        var known = new Dictionary<string,string>{{"Desktop",old}};
        string previousPath=old + @"\report";
        var expected=key + @"\report";
        var temporary=Path.Combine(root,"versions.fluttoprofile");
        for(int version=1;version<=3;version++)
        {
            var selected=new bool[version+11];
            selected[2]=true;
            selected[8]=true;
            if(version>1)selected[12]=true;
            if(version>2)selected[13]=true;
            using(var fs = File.Create(temporary))
            using(var z = new ZipArchive(fs,ZipArchiveMode.Create))
            {
                var manifest=new {Version=version, Sections=selected, Profiles=new[]{new Profile{Name="Legacy "+version}}};
                Put(z,"manifest.json",utf.GetBytes(js.Serialize(manifest)));
                Put(z,"0/settings.json",utf.GetBytes(js.Serialize(new {favorites=new[]{previousPath},history_files=new[]{@"\\private\skip"},masking=new {enabled=true}})));
                Put(z,"0/folder_views.json",utf.GetBytes(js.Serialize(new {version=1,folders=new object[0],options=new Map{{previousPath,new {extensions=false}}}})));
                if(version>1)Put(z,"0/ratings.tsv",utf.GetBytes("1\n4\t"+previousPath+"\n"));
            }
            using(var z=ZipFile.OpenRead(temporary))
            {
                bool[] available;
                var metadata=ReadManifest(z,out available);
                Assert(metadata.Purpose==null && metadata.Known==null && metadata.Volumes==null,"legacy ZIP v"+version);
                var untouched=new Transfer("",metadata.Known,names);
                var legacy=Prepare(z,"0/",available,untouched);
                Assert(js.Serialize(legacy.Settings).Contains("ExampleUserPF") && !legacy.Settings.ContainsKey("history_files")
                    && legacy.Settings.ContainsKey("masking")==(version>2),"legacy fields kept only when selected v"+version);
                metadata.Known=known;
                var manual=new Transfer(old+@" => F:\review",known,names);
                var explicitPaths=Prepare(z,"0/",available,manual);
                Assert(utf.GetString(explicitPaths.Files[Files[8]]).Contains(@"F:\\review") &&
                    (version==1 || explicitPaths.Ratings.ContainsKey(@"F:\review\report")),"explicit rule across sections v"+version);
                var automatic=Prepare(z,"0/",available,new Transfer("",known,names));
                var view=(Map)js.Deserialize<Map>(utf.GetString(automatic.Files[Files[8]]))["options"];
                Assert(view.ContainsKey(expected) && (version==1 || automatic.Ratings.ContainsKey(expected)),
                    "known folder applies to views and ratings v"+version);
            }
        }
    }

    static void TestMigrationFiles()
    {
        var backup=Path.Combine(root,"sample.fluttoprofile");
        var dest=new Profile {Id=Guid.NewGuid().ToString("N"),Name="existing",RequireDelete=false};
        cat.Items.Insert(1,dest);
        Save();
        var views = Path.Combine(Dir(dest.Id),Files[8]);
        var original = new { options=new Map{{@"E:\photos",new {tree=true}}},version=1,folders=new object[0] };
        Json(views,original);
        var previous=File.ReadAllBytes(views);
        WriteSettings(dest.Id,new Map{{"show_extensions",false},{"folder_options",new Map{{@"C:\legacy",new {tree=true}}}}});
        WriteSettings(id,new Map{{"favorites",new[]{@"D:\photos"}},{"history_files",new[]{@"\\private\hidden\x"}},{"show_extensions",true}});
        Json(Path.Combine(root,Files[8]),new { options=new Map{{@"D:\photos",new {markers=0,tree=false}}},version=1,folders=new[]{new {path=@"d:\PHOTOS"}} });
        var pick=Preset(true);
        pick[8]=true;
        pick[1]=false;
        string actual=ViewSummary(current);
        Assert(actual.Contains(T("profile.view_count").Replace("#n","1")), "unique count across layout and settings");
        File.WriteAllText(backup,"keep");
        ExportArchive(current,pick,backup,true, message=>false);
        Assert(File.ReadAllText(backup)=="keep","cancel export retains previous archive");
        ExportArchive(current,pick,backup,true, message=>message.Contains(actual));
        using (var z=ZipFile.OpenRead(backup))
        {
            bool[] available;
            var meta=ReadManifest(z,out available);
            Assert(meta.Purpose=="move" && InitialSections(meta,available).SequenceEqual(pick), "ZIP stores custom migration options");
            string msg="";
            Func<string,bool> cancel = prompt => {msg=prompt;return false;};
            Action<string> warn = prompt => {msg=prompt;};
            var take=(bool[])pick.Clone();
            Assert(!RestoreProfiles(z,meta,available,take,dest,@"D:\ => E:\",true,cancel,warn) &&
                msg.Contains(T("profile.overlap").Replace("#n","1")) && !msg.Contains("hidden") &&
                msg.Contains(@"E:\") && previous.SequenceEqual(File.ReadAllBytes(views)), "destination overlap and cancellation, no private paths");
            Assert(RestoreProfiles(z,meta,available,take,dest,@"D:\ => E:\",true,s=>true,warn) &&
                !ReadSettings(dest.Id).ContainsKey("folder_options") && false.Equals(ReadSettings(dest.Id)["show_extensions"]) &&
                File.ReadAllText(views).Contains(@"E:\\photos"), "explicit overwrite, stale legacy keys removed, appearance retained");
            dest = Normal().Single(p => p.Id == dest.Id);
            var now=File.ReadAllBytes(views);
            take[8]=false;
            RestoreProfiles(z,meta,available,take,dest,@"D:\ => F:\",false,s=>true,warn);
            Assert(now.SequenceEqual(File.ReadAllBytes(views)),"unchecked folder section untouched");
            Assert(!RestoreProfiles(z,meta,available,take,dest,"bad",false,cancel,warn) && msg==T("profile.bad_rule"),"bad rule reopens editor");
        }
        var originalCount = Normal().Count();
        Json(views, new {options=new Map{{@"D:\A",new {hidden=true}},{"F:/a/",new {hidden=false}}},version=1,folders=new object[0]});
        ExportArchive(null,pick,backup);
        using (var z=ZipFile.OpenRead(backup))
        {
            bool[] available;
            var meta=ReadManifest(z,out available);
            string msg="";
            const string rules="D:\\ => E:\\\nF:\\ => E:\\";
            bool result=RestoreProfiles(z,meta,available,pick,null,rules,false,p=>true,p=>msg=p);
            Load();
            Assert(!result && msg.Contains(T("profile.colliding")) && Normal().Count()==originalCount,"conflict in last profile leaves whole batch untouched");
            pick[8]=false;
            Assert(RestoreProfiles(z,meta,available,pick,null,rules,false,p=>true,p=>msg=p) &&
                Normal().Count()==originalCount*2, "retry with collision section excluded");
        }
    }

    static void TestCompactViews()
    {
        var file = Path.Combine(root, Files[8]);
        var archive = Path.Combine(root, "compact.fluttoprofile");
        var pick = new bool[labels.Length];
        pick[8] = true;
        var table = new {
            format = 2, fields = new[]{"hidden", "markers", "tree", "density", "descendants"},
            rules = new[]{new[]{2,1,0,2,1}, new[]{0,256,1,3,0}},
            groups = new object[]{ new object[]{@"\\offline\share\", new[]{"写真","video","__type"}, new[]{0,1,0}} }
        };
        Json(file, new {version = 1, folders = new[]{new{path=@"\\offline\share\写真"}}, options=table});
        Assert(ViewSummary(current).Contains(T("profile.view_count").Replace("#n","3")),"compact folder count");
        ExportArchive(current, pick, archive, true);
        using (var z=ZipFile.OpenRead(archive))
        {
            bool[] available;
            var meta=ReadManifest(z,out available);
            Assert(meta.Version==4 && available.SequenceEqual(pick),"version 4 for grouped views only");
            int before=Normal().Count();
            string conflict=@"\\offline\share\写真 => \\offline\share\video";
            Assert(!RestoreProfiles(z,meta,available,pick,null,conflict,true, text=>true, text=>{} )
                && Normal().Count()==before,"compact collision aborts without writes");
            Assert(RestoreProfiles(z,meta,available,pick,null,@"\\offline\share\写真 => \\other\share\新しい",true,
                text=>text.Contains(@"\\other\share")),"individual child remap");
        }
        var views=js.Deserialize<Map>(File.ReadAllText(Path.Combine(Dir(Normal().Last().Id), Files[8])));
        var kept=OpenViewTable(views);
        var options=(Map)views["options"];
        Assert(kept!=null && js.Serialize(kept["rules"])==js.Serialize(table.rules) &&
            options.Count==3 && (int)options[@"\\other\share\新しい"]==0 &&
            (int)options[@"\\offline\share\video"]==1 && (int)options[@"\\offline\share\__type"]==0,"shared row preserved");
        foreach (var bad in new object[] { new int[]{0,1,2}, new int[]{0,1}, new[]{"0","1","0"} })
        {
            var copy=js.Deserialize<Map>(js.Serialize(table));
            copy["groups"]=new object[]{new object[]{@"C:\", new[]{"a","b","c"}, bad}};
            bool rejected=false;
            try { OpenViewTable(new Map{{"options",copy}}); } catch (InvalidDataException){rejected=true;}
            Assert(rejected, "broken references rejected");
        }
        Console.WriteLine("PASS compact profiles, counts, collision, leaf mapping and malformed data");
    }

    static void TestBulkPaths()
    {
        var pick = new bool[labels.Length];
        pick[8]=true;
        var rules=new Map();
        for (int i=0;i<30000;i++)
            rules.Add(@"\\offline\share\folder"+i, new {tree=true,extensions=false,hidden=false,markers=0,thumbnails=true,sizes=true,density="compact",descendants=true});
        Json(Path.Combine(root,Files[8]),new {version=1,folders=new object[0],options=rules});
        var archive=Path.Combine(root,"large.fluttoprofile");
        var timer=System.Diagnostics.Stopwatch.StartNew();
        var summary=ViewSummary(current);
        var ms1=timer.Elapsed.TotalMilliseconds;
        timer.Restart();
        ExportArchive(current,pick,archive,true);
        var ms2=timer.Elapsed.TotalMilliseconds;
        timer.Restart();
        using(var z=ZipFile.OpenRead(archive))
        {
            bool[] available;
            var meta=ReadManifest(z,out available);
            Assert(RestoreProfiles(z,meta,available,pick,null,@"\\offline\share => \\unused\new",true,
                text=>text.Contains("30000") && text.Contains(@"\\unused\new")),"30k mapped UNC rows accepted");
        }
        var ms3=timer.Elapsed.TotalMilliseconds;
        var result=js.Deserialize<Map>(File.ReadAllText(Path.Combine(Dir(Normal().Last().Id),Files[8])));
        var restored=(Map)result["options"];
        Assert(restored.Count==30000 && restored.Keys.All(k=>k.StartsWith(@"\\unused\new\")) &&
            restored.Values.Cast<Map>().All(row=>false.Equals(row["hidden"]) && (int)row["markers"]==0), "30k overrides preserved");
        Console.WriteLine("METRIC count_ms={0:F1} export_ms={1:F1} restore_ms={2:F1} archive_bytes={3} summary={4}",
            ms1,ms2,ms3,new FileInfo(archive).Length,summary);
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

    // Inventory the native Settings declaration, including fields omitted when saving defaults.
    // Each key has exactly one owner. Adding a key requires an explicit transfer decision.
    public static void CheckArchiveCoverage()
    {
        string rust;
        using (var reader = new StreamReader(typeof(ProfileTests).Assembly.GetManifestResourceStream("settings.rs")))
            rust = reader.ReadToEnd();
        var body = System.Text.RegularExpressions.Regex.Match(rust,
            @"(?ms)^pub\(crate\) struct Settings\s*\{(.*?)^\}");
        if (!body.Success) throw new Exception("Cannot locate the native Settings declaration");
        var native = new HashSet<string>(StringComparer.Ordinal);
        foreach (System.Text.RegularExpressions.Match m in System.Text.RegularExpressions.Regex.Matches(
            body.Groups[1].Value, @"(?m)^[ \t]*(?:pub(?:\([^)]+\))?\s+)?(\w+)\s*:"))
            if (!native.Add(m.Groups[1].Value)) throw new Exception("Duplicate native setting " + m.Groups[1].Value);

        var special = new[] {
            "version other kept", // storage, including unknown and undecodable keys
            "search_filters", // saved conditions and last query have separate rules
            "language start_location desktop_sessions", // profile initialization or separate handling
            "autoplay_drives autoplay_phones autoplay_tabs autostart open_folders_in_arke win_e_opens_arke start_menu start_menu_offered",
            "keep_running tray_icon single_window taskbar_pins_id redirection_guard_by_policy global_search",
            "update_auto update_channel_choice update_checked update_dismissed update_route whats_new_auto whats_new_previewed whats_new_seen whats_new_unread_from",
            "onboarding_done onboarding_offered layout_tip_seen pin_hint_seen quick_access_seen",
            "external_copy external_preview external_preview_switch image_editor video_editor commands open_with_extra",
            "dav_redirects insecure_http remote_places net_places_removed search_defaults_added_back search_excluded search_network search_network_auto search_network_excluded search_skipped_drives",
            "recent_commands start_folder start_workspace tags",
            // Current exclusions, not a recommendation. Review these if the profile policy changes.
            "copy_path_style expand_more_options menu_hidden menu_layout menu_letters menu_order menu_pin_owners menu_pin_seen menu_pin_types menu_pin_verbs menu_pinned mft_list more_options_rows nav_pane_bar",
        };
        var legacy = new HashSet<string>(new[] { "folder_hidden", "marker_modes", "recent" });
        var claimed = new HashSet<string>(StringComparer.Ordinal);
        if (fields.Length != labels.Length) throw new Exception("Archive sections and labels diverged");
        foreach (var group in fields.Concat(special))
            foreach (string key in group.Split(new[]{' '}, StringSplitOptions.RemoveEmptyEntries))
                if (!claimed.Add(key)) throw new Exception("Duplicate archive classification: " + key);
        var missing = native.Except(claimed).OrderBy(k => k).ToArray();
        var stale = claimed.Except(native).Except(legacy).OrderBy(k => k).ToArray();
        if (missing.Length != 0 || stale.Length != 0 || !legacy.IsSubsetOf(claimed) || legacy.Overlaps(native))
            throw new Exception("Review archive policy. Unclassified: " + String.Join(", ", missing)
                + ". Unknown: " + String.Join(", ", stale) + ". Check legacy keys as well.");
        Assert(true, "archive classification for " + native.Count + " native settings and " + legacy.Count + " legacy keys");

        // Check section isolation in both directions, including unselected destination keys.
        var source = new Map();
        var sections = new Dictionary<string,int>();
        for (int i = 1; i < fields.Length; ++i)
            foreach (string key in fields[i].Split(new[]{' '}, StringSplitOptions.RemoveEmptyEntries))
            {
                source[key] = "from-" + key;
                sections.Add(key, i);
            }
        for (int i = 1; i < fields.Length; ++i)
        {
            var choices = new bool[fields.Length];
            choices[i] = true;
            var exported = new Map();
            var restored = source.ToDictionary(p => p.Key, p => (object)"original");
            CopyFields(source, exported, choices, true);
            CopyFields(source, restored, choices, false);
            foreach (var p in sections)
            {
                bool selected = p.Value == i;
                // Export strips the raw background path unless the image itself is included.
                bool included = selected && (p.Key != "background_image" || choices[7]);
                if (exported.ContainsKey(p.Key) != included || (included && !Equals(exported[p.Key], source[p.Key]))
                    || !Equals(restored[p.Key], selected ? source[p.Key] : "original"))
                    throw new Exception("Archive section " + i + " leaked or lost " + p.Key);
            }
        }
        Assert(true, "archive export and restore isolation for " + sections.Count + " keys");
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
                network_thumbnails=false, folder_sizes=false, verify_copies=true, fast_copy=false,
                fast_recycle=false, queue_same_drive=false, external_copy="ignored", win_e_opens_arke=true,
                search_filters=new { saved=new[]{new {name="movies",terms=new[]{"type:video"}}}, inherit=false, last=new[]{"private-filter"} },
                background_transparent=true, background_tolerance=23, background_edges=false
            };
            Json(Path.Combine(root,"settings.json"), sample);
            var s = ReadSettings(id);
            var sanitized = new Map();
            var defaults = Enumerable.Range(0,12).Select(i => i < 9).ToArray();
            CopyFields(s, sanitized, defaults, true);
            var duplicate = new Map();
            CopyFields(s, duplicate, defaults, false);
            foreach (var sampleSettings in new[]{sanitized, duplicate})
            {
                foreach (var optionKey in "network_thumbnails folder_sizes verify_copies fast_copy fast_recycle queue_same_drive".Split(' '))
                    Assert(Equals(sampleSettings[optionKey],s[optionKey]), "missing setting: "+optionKey);
                Assert(!sampleSettings.ContainsKey("external_copy") && !sampleSettings.ContainsKey("win_e_opens_arke"), "machine and executable settings stay local");
                var preset=js.Serialize(sampleSettings["search_filters"]);
                Assert(preset.Contains("movies") && !preset.Contains("private-filter"), "saved filters without search history");
            }
            var fullSettings=new Map();
            CopyFields(s, fullSettings, Preset(false), true);
            Assert(js.Serialize(fullSettings["search_filters"]).Contains("private-filter"), "full backup includes last conditions");
            var onlyHistory = new bool[labels.Length];
            onlyHistory[11] = true;
            var onlyLast = new Map();
            CopyFields(s, onlyLast, onlyHistory, true);
            Assert(!js.Serialize(onlyLast).Contains("movies") && js.Serialize(onlyLast).Contains("private-filter"), "last search alone");
            var filterDest = new Profile {Id=Guid.NewGuid().ToString("N"), Name="RC15"};
            var originalFilters = new Map {{"search_filters", new Map {{"saved", new[]{"A","B","C"}}}}};
            WriteSettings(filterDest.Id,originalFilters);
            foreach (var count in new[]{2,0})
            {
                var incoming = new Incoming { Settings = new Map {{"search_filters", new Map {{"saved", Enumerable.Range(0,count).ToArray()}}}} };
                var plan = new Transfer("");
                CheckDestination(filterDest,incoming,plan);
                var text = plan.Preview();
                Assert(text.Contains("3") && text.Contains(count.ToString()) &&
                    text.Contains(T("profile.filter_clear")) == (count==0),"filter warning "+count);
            }
            var noPreset = new Transfer("");
            CheckDestination(filterDest,new Incoming{Settings=onlyLast},noPreset);
            Assert(!noPreset.Preview().Contains("3") && SavedCount((Map)ReadSettings(filterDest.Id)["search_filters"])==3, "review is read only");
            CopyFields(onlyLast,originalFilters,onlyHistory,false);
            Assert(SavedCount((Map)originalFilters["search_filters"])==3 && js.Serialize(originalFilters).Contains("private-filter"),"history preserves existing filters");
            var prior=new Map{{"search_filters",new Map{{"last", new[]{"keep-this"}}}}};
            CopyFields(sanitized,prior,Preset(true),false);
            Assert(js.Serialize(prior).Contains("keep-this") && js.Serialize(prior).Contains("movies"),"transfer preserves unrelated history");
            var intact=js.Serialize(prior);
            CopyFields(new Map(),prior,defaults,false);
            Assert(js.Serialize(prior)==intact, "legacy archive missing search settings");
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
            var mapped = (Map)new Transfer(@"D:\ => E:\").Remap(js.DeserializeObject(data));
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
                Assert((bool)result["verify_copies"] && !(bool)result["network_thumbnails"] && js.Serialize(result).Contains("movies"), "transfer and search archive round trip");
                Assert(js.Serialize(result).Contains("pinned") && meta.Profiles.Count==1, "archive round trip");
            }
            Assert(!AvailableSections(new Meta { Sections=defaults, Profiles={new Profile()} })[RatingsSection], "v1 has no ratings");
            CheckWindowArchive(defaults);
            CheckBackupLimits(defaults, zip);
            CheckBatchRoundTrip(64);
            CheckBatchRoundTrip(65);
            try { CheckTransfers(); }
            catch (Exception error) { Console.WriteLine(error.GetType().Name + " " + error.Message); throw; }
            var flags = new[] { "search_history", "remember_folders", "remember_commands", "home_recent_files" };
            for (int bits = 0; bits < 16; ++bits)
            {
                var from = js.Deserialize<Map>(js.Serialize(new {
                    history_policy = new { files=false, tabs=false, windows=0, generations=0, rules=new[]{ "private-path" } },
                    masking = new { enabled=true, rules=new[]{ "private-mask" } },
                    history_files=new[]{"private-history"}, recent_commands=new[]{"private-command"}
                }));
                for (int i=0; i<flags.Length; i++) from[flags[i]] = (bits & (1<<i)) != 0;
                var cloned = new Map();
                DuplicateSettings(from, cloned);
                var moved = new Map();
                var migration = Preset(true);
                CopyFields(from, moved, migration, true);
                NewProfilePolicy(from, moved, migration);
                var fresh = new Map();
                CopyFields(moved, fresh, migration, false);
                NewProfilePolicy(moved, fresh, migration);
                var keep = new Map { {"masking", "local"}, {"history_policy", "local"} };
                CopyFields(moved, keep, migration, false);
                Assert(flags.All(k => Equals(cloned[k],from[k]) && Equals(fresh[k],from[k]))
                    && !js.Serialize(fresh).Contains("private-") && false.Equals(((Map)fresh["history_policy"])["files"])
                    && !cloned.ContainsKey("history_files") && !cloned.ContainsKey("recent_commands")
                    && true.Equals(((Map)cloned["masking"])["enabled"]) && js.Serialize(cloned).Contains("private-path")
                    && "local".Equals(keep["masking"]) && "local".Equals(keep["history_policy"]), "privacy flags "+bits);
            }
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
            var remapped=new Transfer(@"D:\ => E:\").Remap(js.DeserializeObject(js.Serialize(snapshot)));
            Assert(js.Serialize(remapped).Contains(@"E:\\work"),"remap saved tabs");
            Json(book,snapshot);
            var raw=File.ReadAllBytes(book);
            var backups=new[]{"settings-before-folder-merge.json","views-before-folder-merge.json"};
            foreach(var leaf in backups) File.WriteAllBytes(Path.Combine(root,leaf),before);
            Seal(id,true);
            foreach(var leaf in backups) Assert(!File.Exists(Path.Combine(root,leaf)) && File.Exists(Path.Combine(root,leaf+".locked")),"seal migration backup");
            Assert(!File.Exists(Path.Combine(root,"settings.json")) && File.Exists(Path.Combine(root,"settings.json.locked")), "lock");
            Assert(!File.Exists(book) && File.Exists(book+".locked"),"lock saved tabs");
            Seal(id,false);
            Assert(raw.SequenceEqual(File.ReadAllBytes(book)), "unlock saved tabs");
            foreach(var leaf in backups) Assert(before.SequenceEqual(File.ReadAllBytes(Path.Combine(root,leaf))),"restore migration backup");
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
