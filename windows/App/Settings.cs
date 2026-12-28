namespace TokenRail;

sealed class Settings : Form
{
    readonly Label[] status = new Label[2];

    public void UpdateReadings(Dictionary<Agent, Reading> readings)
    {
        foreach (var (agent, r) in readings)
        {
            status[(int)agent].Text = r.Files == 0 ? "Waiting for local logs" :
                $"{r.Files:N0} files  ·  {r.Responses:N0} responses today  ·  {r.Tokens.Total:N0} processed tokens";
            if (r.Errors > 0) status[(int)agent].Text += "  •  Partial scan";
        }
    }

    public Settings(Preferences prefs, bool first, Action<Preferences> apply)
    {
        Text = first ? "Welcome to TokenRail" : "TokenRail settings";
        Icon = Icon.ExtractAssociatedIcon(Environment.ProcessPath!);
        AutoScaleDimensions = new SizeF(96, 96);
        AutoScaleMode = AutoScaleMode.Dpi;
        StartPosition = FormStartPosition.CenterScreen;
        MaximizeBox = false;
        ClientSize = new Size(460, 500);
        MinimumSize = new Size(390, 420);
        Padding = new Padding(14);
        var introduction = new Label {
            Dock = DockStyle.Top, Height = 64, Padding = new Padding(2, 0, 2, 6),
            Text = "TokenRail reads Claude Code and Codex logs locally every 15 seconds. " +
                   "Run a prompt in either CLI to get started. Hover to expand, click to pin, " +
                   "or right-click the tray icon for controls."
        };
        var tabs = new TabControl { Dock = DockStyle.Fill };
        var buttons = new FlowLayoutPanel {
            Dock = DockStyle.Bottom, Height = 46, FlowDirection = FlowDirection.RightToLeft,
            Padding = new Padding(0, 9, 0, 0)
        };
        var save = new Button { Text = first ? "Start tracking" : "Save changes", Size = new(124, 30) };
        var cancel = new Button { Text = "Cancel", DialogResult = DialogResult.Cancel, Size = new(88, 30) };
        var credits = new Button { Text = "Icon credits", Size = new(100, 30) };
        credits.Click += (_, _) => {
            using var reader = new StreamReader(typeof(Settings).Assembly.GetManifestResourceStream("Icons.LICENSE")!);
            MessageBox.Show(this, reader.ReadToEnd(), "Provider icons");
        };
        buttons.Controls.AddRange([save, cancel, credits]);
        AcceptButton = save;
        CancelButton = cancel;
        Controls.AddRange([tabs, introduction, buttons]);

        TabPage Page(string title)
        {
            var page = new TabPage(title) { UseVisualStyleBackColor = true, AutoScroll = true };
            tabs.TabPages.Add(page);
            return page;
        }
        static Label Caption(TabPage page, int y, string text, int width = 152, int height = 24)
        {
            var label = new Label { Text = text, Location = new(14, y), Size = new(width, height),
                TextAlign = ContentAlignment.MiddleLeft };
            page.Controls.Add(label);
            return label;
        }
        static ComboBox Choice(TabPage page, int y, string text, string[] options, int index)
        {
            Caption(page, y, text);
            var combo = new ComboBox { DropDownStyle = ComboBoxStyle.DropDownList,
                Location = new(170, y), Width = 220 };
            combo.Items.AddRange(options);
            combo.SelectedIndex = Math.Clamp(index, 0, options.Length - 1);
            page.Controls.Add(combo);
            return combo;
        }
        static NumericUpDown Number(TabPage page, int y, string text, decimal value, decimal max, int decimals = 0)
        {
            Caption(page, y, text);
            var number = new NumericUpDown { Location = new(170, y), Width = 220, ThousandsSeparator = true,
                Maximum = max, DecimalPlaces = decimals, Value = Math.Clamp(value, 0, max),
                Increment = decimals == 0 ? 1 : .1m };
            page.Controls.Add(number);
            return number;
        }

        var rail = Page("Rail");
        CheckBox Toggle(int y, string text, bool value)
        {
            var toggle = new CheckBox { Text = text, Location = new(14, y), AutoSize = true, Checked = value };
            rail.Controls.Add(toggle);
            return toggle;
        }
        var theme = Choice(rail, 14, "Rail theme", Enum.GetNames<Theme>(), (int)prefs.Theme);
        var metric = Choice(rail, 49, "Show", ["% or tokens", "Tokens", "Estimated cost"], (int)prefs.Metric);
        var layout = Choice(rail, 84, "Layout", Enum.GetNames<LayoutMode>(), (int)prefs.Layout);
        var edge = Choice(rail, 119, "Screen edge", Enum.GetNames<Edge>(), (int)prefs.Edge);
        var screens = Screen.AllScreens;
        var choices = screens.Select((s, i) => $"Display {i + 1} · {s.Bounds.Width} × {s.Bounds.Height}").Prepend("Primary display").ToArray();
        var display = Choice(rail, 154, "Monitor", choices, Array.FindIndex(screens, s => s.DeviceName == prefs.Display) + 1);
        var position = Number(rail, 189, "Along edge (%)", prefs.Position, 100);
        var compact = Toggle(222, "Minimal view", prefs.Compact);
        var colors = Toggle(250, "Colored model icons", prefs.ColoredIcons);
        var fold = Toggle(278, "Fold into an orb when the pointer leaves", prefs.Fold);
        var notify = Toggle(306, "Notify at 80% and 100% of a daily limit", prefs.Notify);

        Func<Budget> Costs(Agent agent, string title)
        {
            var page = Page(title);
            var b = prefs.For(agent);
            status[(int)agent] = Caption(page, 8, "Checking local logs…", 390, 36);
            var cap = Number(page, 50, "Daily token cap", b.Cap, 1_000_000_000_000);
            var dollars = Number(page, 84, "Daily budget (USD)", b.Dollars, 1_000_000, 2);
            Caption(page, 117, "Estimated USD per million tokens across all models", 390);
            var input = Number(page, 148, "Uncached input", b.Input, 100_000, 4);
            var output = Number(page, 182, "Output", b.Output, 100_000, 4);
            var read = Number(page, 216, "Cache reads", b.Read, 100_000, 4);
            var write = Number(page, 250, "Cache writes", b.Write, 100_000, 4);
            Caption(page, 282, "Zero disables a limit or makes a rate free. Caps include cache reads. " +
                "The ring shows the higher percentage.", 390, 52);
            return () => new(cap.Value, dollars.Value, input.Value, output.Value, read.Value, write.Value);
        }
        var claude = Costs(Agent.Claude, "Claude Code");
        var codex = Costs(Agent.Codex, "Codex");
        save.Click += (_, _) => {
            var next = new Preferences((Theme)theme.SelectedIndex, (LayoutMode)layout.SelectedIndex,
                (Edge)edge.SelectedIndex, (int)position.Value,
                display.SelectedIndex == 0 ? "" : screens[display.SelectedIndex - 1].DeviceName,
                (Metric)metric.SelectedIndex, compact.Checked, fold.Checked, notify.Checked, claude(), codex(), colors.Checked);
            foreach (Agent agent in Enum.GetValues<Agent>())
                if (next.For(agent) is { Dollars: > 0, Priced: false })
                {
                    tabs.SelectedIndex = (int)agent + 1;
                    MessageBox.Show(this, "Enter a token rate to estimate spending, or set the daily USD budget to zero.", Text);
                    return;
                }
            try { apply(next); Close(); }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
            {
                MessageBox.Show(this, ex.Message, "Couldn’t save settings");
            }
        };
    }
}
