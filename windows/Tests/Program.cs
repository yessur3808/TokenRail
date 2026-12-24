using TokenRail;
using System.Text.Json;

int checks = 0;
void Equal<T>(T expected, T actual)
{
    if (!Equals(expected, actual)) throw new Exception($"Expected {expected}, got {actual}");
    checks++;
}

var temp = Directory.CreateTempSubdirectory("TokenRail-tests-");
try
{
    string Fixture(string dir, string file) => Path.Combine(temp.CreateSubdirectory(dir).FullName, file + ".jsonl");
    var today = DateOnly.FromDateTime(DateTime.Today);
    var now = DateTime.Today.AddHours(12).ToUniversalTime();
    var roots = Scanner.Roots(temp.FullName, Path.Combine(temp.FullName, "custom"), null);
    var scanner = new Scanner();
    Reading Scan(Agent a) => scanner.Scan(roots, today)[a];
    Equal(0, Scan(Agent.Claude).Files);

    var claude = Fixture(".claude/projects/repo/subagents", "a");
    string Claude(string id, int output, int minutes = 0) => JsonSerializer.Serialize(new {
        type = "assistant", timestamp = now.AddMinutes(minutes),
        message = new { id, usage = new { input_tokens = 30, output_tokens = output,
            cache_read_input_tokens = 90, cache_creation_input_tokens = 4 } }
    }) + "\n";
    File.WriteAllText(claude, "broken\n" + Claude("old", 1, -1440) + Claude("bad", -1) + Claude("m", 1));
    File.Copy(claude, Fixture("custom/projects", "copy"));
    Equal(new Reading(new(30, 1, 90, 4), 2, 1, 0), Scan(Agent.Claude));
    var update = Claude("m", 15, 1);
    File.AppendAllText(claude, update[..^7]);
    Equal(125L, Scan(Agent.Claude).Tokens.Total);
    File.AppendAllText(claude, update[^7..]);
    Equal(49L, Scan(Agent.Claude).Tokens.Fresh);
    Equal(139L, Scan(Agent.Claude).Tokens.Total);
    File.WriteAllText(claude, Claude("new", 2));
    Equal(2, Scan(Agent.Claude).Responses);
    File.WriteAllText(claude, Claude("replacement", 8) + Claude("other", 5));
    Equal(3, Scan(Agent.Claude).Responses);
    Equal(14L, Scan(Agent.Claude).Tokens.Output);
    File.Delete(claude);
    Equal(1, Scan(Agent.Claude).Responses);

    var codex = Fixture(".codex/sessions/2026/01", "b");
    string Meta(string id, string? forked_from_id = null) => JsonSerializer.Serialize(new {
        type = "session_meta", payload = new { id, forked_from_id }
    }) + "\n";
    var usage = new { input_tokens = 95, output_tokens = 5, cached_input_tokens = 40,
        reasoning_output_tokens = 3, total_tokens = 100 };
    string Snapshot(int n, int days = 0) => JsonSerializer.Serialize(new {
        type = "event_msg", timestamp = now.AddDays(days),
        payload = new { type = "token_count", info = new {
            last_token_usage = usage, total_token_usage = new { total_tokens = n }
        } }
    }) + "\n";
    string Response(string id, object counters) => JsonSerializer.Serialize(new {
        type = "token_usage_record", timestamp = now, payload = new { response_id = id, usage = counters }
    }) + "\n";
    File.WriteAllText(codex, Meta("s1") + Snapshot(100, -1) + Snapshot(100) + Snapshot(200) + Snapshot(200));
    File.Copy(codex, Fixture(".codex/archived_sessions", "copied"));
    Equal(new Usage(55, 5, 40, 0), Scan(Agent.Codex).Tokens);
    File.AppendAllText(codex, Snapshot(300));
    Equal(200L, Scan(Agent.Codex).Tokens.Total);
    File.WriteAllText(Fixture(".codex/sessions", "resumed"), Meta("s1") + Snapshot(300) + Snapshot(400));
    Equal(300L, Scan(Agent.Codex).Tokens.Total);
    var modern = Fixture(".codex/sessions", "modern");
    File.WriteAllText(modern, Meta("s2") + Snapshot(100) + Response("r1", usage) + Snapshot(200));
    var fork = Fixture(".codex/sessions", "fork");
    File.WriteAllText(fork, Meta("s3", "s2") + Snapshot(100) + Response("r1", usage));
    Equal(400L, Scan(Agent.Codex).Tokens.Total);
    File.AppendAllText(fork, Response("r2", new { input_tokens = 10, cached_input_tokens = 80,
        cache_write_input_tokens = 5, output_tokens = 5, total_tokens = 100 }));
    Equal(new Usage(230, 25, 240, 5), Scan(Agent.Codex).Tokens);
    Equal(0L, scanner.Scan(roots, today.AddDays(1))[Agent.Codex].Tokens.Total);
    Equal(500L, Scan(Agent.Codex).Tokens.Total);
    var alt = Fixture("codex-home/sessions", "cache");
    File.WriteAllText(alt, Meta("s4") + Response("r3", new { input_tokens = 100,
        cached_input_tokens = 20, cache_write_input_tokens = 10, output_tokens = 10, total_tokens = 110 }));
    var extra = Scanner.Roots(temp.FullName, null, Path.Combine(temp.FullName, "codex-home"));
    Equal(new Usage(300, 35, 260, 15), scanner.Scan(extra, today)[Agent.Codex].Tokens);
    Equal(500L, Scan(Agent.Codex).Tokens.Total);

    var budget = new Budget(100_000, 3, 2, 10, 1, 5);
    var tokens = new Usage(10_000, 20_000, 50_000, 10_000);
    Equal(.32m, budget.Estimate(tokens));
    Equal((.9m, "Cap"), budget.Limit(tokens));
    Equal((1.6m, "Budget"), (budget with { Dollars = .2m }).Limit(tokens));
    var alerts = new Alerts();
    Equal(0, alerts.Check(today, Agent.Codex, .79m));
    Equal(80, alerts.Check(today, Agent.Codex, .8m));
    Equal(0, alerts.Check(today, Agent.Codex, .9m));
    Equal(100, alerts.Check(today, Agent.Codex, 1m));
    Equal(100, alerts.Check(today.AddDays(1), Agent.Codex, 1m));
    Console.WriteLine($"{checks} checks passed.");
}
finally { temp.Delete(true); }
