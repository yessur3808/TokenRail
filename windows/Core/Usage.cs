namespace TokenRail;

public enum Agent { Claude, Codex }

public readonly record struct Usage(long Input, long Output, long Read, long Write)
{
    public long Fresh => Input + Output + Write;
    public long Total => Fresh + Read;
    public static Usage operator +(Usage a, Usage b) =>
        new(a.Input + b.Input, a.Output + b.Output, a.Read + b.Read, a.Write + b.Write);
}

public record Budget(decimal Cap = 0, decimal Dollars = 0, decimal Input = 0,
    decimal Output = 0, decimal Read = 0, decimal Write = 0)
{
    public bool Priced => Input + Output + Read + Write > 0;
    public decimal Estimate(Usage u) =>
        (Input * u.Input + Output * u.Output + Read * u.Read + Write * u.Write) / 1_000_000;
    public (decimal Ratio, string Label) Limit(Usage u)
    {
        var tokens = Cap > 0 ? u.Total / Cap : 0;
        var spend = Dollars > 0 && Priced ? Estimate(u) / Dollars : 0;
        if (Dollars > 0 && Priced && (Cap == 0 || spend > tokens)) return (spend, "Budget");
        return Cap > 0 ? (tokens, "Cap") : (0, "");
    }
}

public class Alerts
{
    readonly Dictionary<Agent, int> seen = [];
    DateOnly date;

    public int Check(DateOnly day, Agent agent, decimal ratio)
    {
        if (day != date) { seen.Clear(); date = day; }
        var level = ratio >= 1 ? 100 : ratio >= .8m ? 80 : 0;
        if (level <= seen.GetValueOrDefault(agent)) return 0;
        return seen[agent] = level;
    }
}
