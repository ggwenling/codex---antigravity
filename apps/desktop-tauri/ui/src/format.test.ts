import { describe, expect, it } from "vitest";
import { formatCount, formatRate, formatTokens } from "./format";

describe("presentation only", () => {
  it("compacts token totals without inventing a price", () => {
    expect(formatTokens(14_820_000)).toBe("14.82M");
    expect(formatTokens(42_500)).toBe("42.5k");
    expect(formatTokens(900)).toBe("900");
    expect(formatCount(312)).toBe("312");
  });

  it("prints a rate or an em dash", () => {
    expect(formatRate(0.684)).toBe("68.4%");
    expect(formatRate(null)).toBe("—");
  });
});
