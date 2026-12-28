using System.Diagnostics;
using System.Text.Json;

namespace TokenRail;

enum Theme { System, Light, Dark }
enum LayoutMode { Vertical, Horizontal }
enum Edge { Right, Left, Top, Bottom }
enum Metric { LimitOrTokens, Tokens, Cost }

record Preferences(Theme Theme = Theme.System, LayoutMode Layout = LayoutMode.Vertical,
    Edge Edge = Edge.Right, int Position = 50, string Display = "", Metric Metric = Metric.LimitOrTokens,
    bool Compact = true, bool Fold = true, bool Notify = true, Budget? Claude = null, Budget? Codex = null,
    bool ColoredIcons = false)
{
    public Budget For(Agent agent) => (agent == Agent.Claude ? Claude : Codex) ?? new();

    public static Preferences Load(string path)
    {
        try { return JsonSerializer.Deserialize<Preferences>(File.ReadAllText(path)) ?? new(); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { return new(); }
    }

    public void Save(string path)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        File.WriteAllText(path + ".tmp", JsonSerializer.Serialize(this));
        File.Move(path + ".tmp", path, true);
    }
}

static class Program
{
    static string Folder(Environment.SpecialFolder folder) => Environment.GetFolderPath(folder);

    [STAThread]
    static int Main(string[] args)
    {
        ApplicationConfiguration.Initialize();
        try
        {
            if (args is ["--smoke-test"]) return Smoke();
            if (args is ["--install"]) return Install();
            using var mutex = new Mutex(true, @"Local\TokenRail.Desktop", out bool first);
            if (!first)
            {
                MessageBox.Show("TokenRail is already running. Look in the taskbar’s hidden icons.", "TokenRail");
                return 0;
            }
            var path = Path.Combine(Folder(Environment.SpecialFolder.LocalApplicationData), "TokenRail", "settings.json");
            var roots = Scanner.Roots(Folder(Environment.SpecialFolder.UserProfile),
                Environment.GetEnvironmentVariable("CLAUDE_CONFIG_DIR"),
                Environment.GetEnvironmentVariable("CODEX_HOME"));
            using var rail = new Rail(path, roots);
            Application.Run(rail);
            return 0;
        }
        catch (Exception e)
        {
            if (args is ["--smoke-test"]) Console.Error.WriteLine(e);
            else
                MessageBox.Show(e.Message, "TokenRail", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

    static int Install()
    {
        var dir = Path.Combine(Folder(Environment.SpecialFolder.LocalApplicationData), "Programs", "TokenRail");
        if (MessageBox.Show($"Install TokenRail for your Windows user and add a Start menu shortcut?\n\n{dir}\n\n" +
            "Quit any running copy before updating. Settings are preserved.", "Install TokenRail",
            MessageBoxButtons.OKCancel, MessageBoxIcon.Information) != DialogResult.OK) return 0;
        var target = InstallFiles(dir, Folder(Environment.SpecialFolder.Programs));
        Process.Start(new ProcessStartInfo(target) { WorkingDirectory = dir });
        return 0;
    }

    static string InstallFiles(string dir, string programs)
    {
        var target = Path.Combine(dir, "TokenRail.exe");
        Directory.CreateDirectory(dir);
        if (!string.Equals(Environment.ProcessPath, target, StringComparison.OrdinalIgnoreCase))
        {
            File.Copy(Environment.ProcessPath!, target + ".new", true);
            File.Move(target + ".new", target, true);
        }
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell", true)!)!;
        Directory.CreateDirectory(programs);
        dynamic link = shell.CreateShortcut(Path.Combine(programs, "TokenRail.lnk"));
        link.TargetPath = target;
        link.WorkingDirectory = dir;
        link.Save();
        return target;
    }

    // The packaged executable can exercise both forms without accessing the user's logs or settings.
    static int Smoke()
    {
        var temp = Directory.CreateTempSubdirectory("TokenRail-smoke-");
        try
        {
            var path = Path.Combine(temp.FullName, "settings.json");
            var prefs = new Preferences(Theme: Theme.Light, Claude: new Budget(1000), ColoredIcons: true);
            prefs.Save(path);
            if (Preferences.Load(path) != prefs) return 2;
            var shortcut = Path.Combine(temp.FullName, "Start Menu");
            var installed = InstallFiles(Path.Combine(temp.FullName, "Programs"), shortcut);
            if (!File.Exists(Path.Combine(shortcut, "TokenRail.lnk")) ||
                new FileInfo(installed).Length != new FileInfo(Environment.ProcessPath!).Length) return 3;
            var log = temp.CreateSubdirectory(".claude/projects/fixture");
            File.WriteAllText(Path.Combine(log.FullName, "test.jsonl"), JsonSerializer.Serialize(new {
                type = "assistant", timestamp = DateTimeOffset.Now,
                message = new { id = "fixture", usage = new { input_tokens = 820 } }
            }));
            using var rail = new Rail(path, Scanner.Roots(temp.FullName, null, null), smoke: true);
            rail.CheckViews();
            return 0;
        }
        finally { temp.Delete(true); }
    }
}
