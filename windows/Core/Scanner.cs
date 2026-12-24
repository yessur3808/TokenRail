using System.Text.Json;

namespace TokenRail;

public record Reading(Usage Tokens, int Files, int Responses, int Errors);

public sealed class Scanner
{
    public static IEnumerable<(Agent, string)> Roots(string profile, string? claude, string? codex)
    {
        foreach (var root in new[] { claude, Path.Combine(profile, ".claude"), Path.Combine(profile, ".config", "claude") })
            if (!string.IsNullOrWhiteSpace(root))
                yield return (Agent.Claude, Path.Combine(root, "projects"));
        foreach (var root in new[] { codex, Path.Combine(profile, ".codex") })
            if (!string.IsNullOrWhiteSpace(root))
                foreach (var dir in new[] { "sessions", "archived_sessions" })
                    yield return (Agent.Codex, Path.Combine(root, dir));
    }

    record Entry(string Key, DateTimeOffset Time, Usage Usage, string? Session = null, bool Response = false);
    sealed class Cursor(string session)
    {
        public string Session = session;
        public bool Child, Partial;
        public long Length, HighWater;
        public int Tail;
        public DateTime Written, Created;
        public List<Entry> Entries = [];
    }

    readonly Dictionary<string, Cursor> cache = new(StringComparer.OrdinalIgnoreCase);
    DateOnly date;

    // Only normalized counters and IDs survive between polls. Rebuild from disk on day change.
    public Dictionary<Agent, Reading> Scan(IEnumerable<(Agent, string)> roots, DateOnly day)
    {
        if (date != day) { cache.Clear(); date = day; }
        var active = new HashSet<string>(cache.Comparer);
        var result = new Dictionary<Agent, Reading>();
        foreach (Agent agent in Enum.GetValues<Agent>())
        {
            int files = 0, errors = 0;
            var entries = new List<Entry>();
            foreach (var (source, dir) in roots.Distinct())
            {
                if (agent != source || !Directory.Exists(dir)) continue;
                try
                {
                    var options = new EnumerationOptions {
                        RecurseSubdirectories = true, AttributesToSkip = FileAttributes.ReparsePoint
                    };
                    foreach (var file in new DirectoryInfo(dir).EnumerateFiles("*.jsonl", options))
                    {
                        if (!active.Add(file.FullName)) continue;
                        files++;
                        try
                        {
                            if (DateOnly.FromDateTime(file.LastWriteTime) < day) continue;
                            entries.AddRange(Read(file, agent, day));
                        }
                        catch (Exception e) when (e is IOException or UnauthorizedAccessException)
                        {
                            cache.Remove(file.FullName);
                            errors++;
                        }
                    }
                }
                catch (Exception e) when (e is IOException or UnauthorizedAccessException or ArgumentException)
                {
                    errors++;
                }
            }

            // Modern Codex writes both individual responses and legacy running snapshots.
            // Prefer response IDs across the session, even if a copy has only snapshots.
            var modern = entries.Where(x => x.Response)
                .Select(x => x.Session).ToHashSet();
            var unique = new Dictionary<string, Entry>();
            foreach (var e in entries)
            {
                if (!e.Response && e.Session is string session && modern.Contains(session)) continue;
                string id = e.Key;
                if (!unique.TryGetValue(id, out var old) || old.Time < e.Time ||
                    (old.Time == e.Time && old.Usage.Total < e.Usage.Total))
                    unique[id] = e;
            }
            result[agent] = new(unique.Values.Aggregate(default(Usage), (sum, e) => sum + e.Usage),
                files, unique.Count, errors);
        }
        foreach (var stale in cache.Keys.Except(active, cache.Comparer).ToArray()) cache.Remove(stale);
        return result;
    }

    List<Entry> Read(FileInfo file, Agent agent, DateOnly day)
    {
        var key = file.FullName;
        var length = file.Length;
        cache.TryGetValue(key, out var cursor);
        if (cursor != null && cursor.Created == file.CreationTimeUtc &&
            cursor.Length == length && cursor.Written == file.LastWriteTimeUtc) return cursor.Entries;
        using var stream = file.Open(FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
        if (cursor == null || cursor.Created != file.CreationTimeUtc || cursor.Partial || length <= cursor.Length ||
            cursor.Tail != TailHash(stream, cursor.Length))
            cache[key] = cursor = new(Path.GetFileNameWithoutExtension(file.Name));

        stream.Position = cursor.Length;
        using var reader = new StreamReader(stream);
        while (reader.ReadLine() is string line)
        {
            if (agent == Agent.Claude ? !line.Contains("\"usage\"") :
                !(line.Contains("\"token_count\"") || line.Contains("\"token_usage_record\"") ||
                  line.Contains("\"session_meta\""))) continue;
            try
            {
                using var json = JsonDocument.Parse(line);
                Parse(json.RootElement, agent, cursor, day);
            }
            catch (JsonException) { } // Invalid or interrupted lines aren't usage.
        }

        cursor.Length = stream.Position;
        cursor.Created = file.CreationTimeUtc;
        cursor.Written = file.LastWriteTimeUtc;
        cursor.Tail = TailHash(stream, cursor.Length);
        if (cursor.Length > 0)
        {
            stream.Position = cursor.Length - 1;
            cursor.Partial = stream.ReadByte() != '\n';
        }
        return cursor.Entries;
    }

    // A truncate-and-rewrite can grow beyond the previous offset between polls.
    // Verify the append boundary without storing conversation text.
    static int TailHash(FileStream stream, long end)
    {
        Span<byte> bytes = stackalloc byte[(int)Math.Min(end, 512)];
        stream.Position = end - bytes.Length;
        stream.ReadExactly(bytes);
        var hash = new HashCode();
        hash.AddBytes(bytes);
        return hash.ToHashCode();
    }

    static JsonElement Field(JsonElement v, string name) =>
        v.ValueKind == JsonValueKind.Object && v.TryGetProperty(name, out var p) ? p : default;

    static string? Text(JsonElement v, string name) =>
        Field(v, name) is { ValueKind: JsonValueKind.String } p && !string.IsNullOrWhiteSpace(p.GetString())
            ? p.GetString() : null;

    static long Count(JsonElement v, string name)
    {
        var field = Field(v, name);
        if (field.ValueKind is JsonValueKind.Undefined or JsonValueKind.Null) return 0;
        if (field.ValueKind == JsonValueKind.Number && field.TryGetInt64(out long n) &&
            n is >= 0 and <= 1_000_000_000_000) return n;
        throw new JsonException();
    }

    static void Parse(JsonElement root, Agent agent, Cursor cursor, DateOnly day)
    {
        var type = Text(root, "type");
        var p = Field(root, "payload");
        if (agent == Agent.Codex && type == "session_meta")
        {
            cursor.Session = Text(p, "id") ?? Text(p, "session_id") ?? cursor.Session;
            cursor.Child = Text(p, "forked_from_id") != null || Text(p, "parent_thread_id") != null;
            return;
        }
        if (Field(root, "timestamp") is not { ValueKind: JsonValueKind.String } stamp ||
            !stamp.TryGetDateTimeOffset(out var time)) return;
        var today = DateOnly.FromDateTime(time.LocalDateTime) == day;
        if (agent == Agent.Claude)
        {
            var m = Field(root, "message");
            if (!today || type != "assistant" || Text(m, "model") == "<synthetic>") return;
            var u = Field(m, "usage");
            Usage usage = new(Count(u, "input_tokens"), Count(u, "output_tokens"),
                Count(u, "cache_read_input_tokens"), Count(u, "cache_creation_input_tokens"));
            var id = Text(m, "id") ?? Text(root, "requestId") ?? Text(root, "uuid");
            if (usage.Total > 0 && id != null) cursor.Entries.Add(new(id, time, usage));
            return;
        }

        var session = cursor.Session;
        bool response = type == "token_usage_record";
        if (!response && (type != "event_msg" || Text(p, "type") != "token_count" || cursor.Child)) return;
        var info = Field(p, "info");
        var data = response ? Field(p, "usage") : Field(info, "last_token_usage");
        long input = Count(data, "input_tokens"), output = Count(data, "output_tokens"),
            read = Count(data, "cached_input_tokens"), write = Count(data, "cache_write_input_tokens"),
            total = Count(data, "total_tokens");
        // Codex versions differ on whether input already contains cache reads and writes.
        if (total == 0 || total != input + output + read + write)
            input -= total > 0 && total == input + output ? read + write : read;
        Usage tokens = new(input, output, read, write);
        if (input < 0 || tokens.Total == 0) return;
        string key;
        if (response)
        {
            string id = Text(p, "response_id") ?? $"{session}/{time.UtcTicks}/{tokens.Total}";
            key = $"response:{id}";
        }
        else
        {
            long cumulative = Count(Field(info, "total_token_usage"), "total_tokens");
            if (cumulative <= cursor.HighWater) return;
            bool resumed = cursor.HighWater == 0 && total > 0 && cumulative > total;
            cursor.HighWater = cumulative;
            if (resumed) return; // Resumed logs may open with yesterday's previous response.
            key = $"{session}/{cumulative}";
        }
        if (today) cursor.Entries.Add(new(key, time, tokens, session, response));
    }
}
