"""External MCP SDK acceptance + measured tokenizer payload benchmark (no model API)."""
import asyncio
import json
import sys
import time
from pathlib import Path
from importlib.metadata import version
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
import tiktoken

def pack(x):
    return json.dumps(x, ensure_ascii=False, separators=(",", ":"))

async def call(session, name, args, transcript):
    start = time.perf_counter()
    result = await session.call_tool(name, arguments=args)
    assert not result.isError, result
    assert len(result.content) == 1 and result.content[0].type == "text", result
    raw = result.content[0].text
    transcript.extend([pack({"name": name, "arguments": args}), raw])
    return json.loads(raw), (time.perf_counter() - start) * 1000

async def run(exe, calls, grouped):
    setup, payload = [], []
    async with stdio_client(StdioServerParameters(command=str(exe), args=["mcp-stdio"])) as (read, write):
        async with ClientSession(read, write) as session:
            init = await session.initialize()
            assert init.protocolVersion == "2025-11-25", init
            tools = await session.list_tools()
            assert {"discover_compact","negotiate_compact","execute_compact","editorial_batch"} <= {t.name for t in tools.tools}
            catalog, _ = await call(session, "discover_compact", {}, setup)
            digest = catalog["digest"]
            negotiation, _ = await call(session, "negotiate_compact", {"digest":digest,"ids":[4,11]}, setup)
            assert all(row[1] for row in negotiation["capabilities"])
            values, elapsed = [], 0
            if grouped:
                result, elapsed = await call(session,"execute_compact",{"digest":digest,"calls":calls},payload)
                assert not result["errors"] and not result["blocked"]
                values = [result["results"][i] for i in result["map"]]
                assert result["executed"] + result["reused"] == len(calls)
            else:
                for op in calls:
                    result, ms = await call(session,"execute_compact",{"digest":digest,"calls":[op]},payload)
                    assert not result["errors"] and not result["blocked"]
                    values.append(result["results"][0])
                    elapsed += ms
            assert all(row[1] for row in values)
            return {"setup":setup,"payload":payload,"values":values,"elapsed_ms":elapsed,"calls":1 if grouped else len(calls),"protocol":init.protocolVersion}

def measure(transcript, encoding):
    return sum(len(encoding.encode(s, disallowed_special=())) for s in transcript)

async def main():
    exe = Path(sys.argv[1]).resolve()
    out = Path(sys.argv[2])
    calls = [[11, (i%8)*1600] if i%2==0 else [4,[0,1,(i%8)/8]] for i in range(32)]
    baseline = await run(exe, calls, False)
    compact = await run(exe, calls, True)
    assert baseline["values"] == compact["values"], "Native result mismatch"
    counts = {}
    for name in ("cl100k_base","o200k_base"):
        enc = tiktoken.get_encoding(name)
        b = measure(baseline["payload"],enc)
        c = measure(compact["payload"],enc)
        bs = measure(baseline["setup"],enc)
        cs = measure(compact["setup"],enc)
        counts[name] = {"individual_payload_tokens":b,"grouped_payload_tokens":c,"reduction_pct":100*(1-c/b),"individual_with_setup":b+bs,"grouped_with_setup":c+cs,"with_setup_reduction_pct":100*(1-(c+cs)/(b+bs))}
    report={"status":"PASS","scope":"external Python MCP SDK stdio; actual tokenizer counts of serialized tool names, arguments and result text; no model API, no billed usage, excludes system prompts/tool definitions and transport envelopes","sdk":version("mcp"),"tokenizer":version("tiktoken"),"protocol":compact["protocol"],"equivalent":True,"operations":len(calls),"individual_calls":baseline["calls"],"grouped_calls":compact["calls"],"individual_ms":baseline["elapsed_ms"],"grouped_ms":compact["elapsed_ms"],"token_counts":counts}
    out.parent.mkdir(parents=True,exist_ok=True)
    out.write_text(json.dumps(report,indent=2),encoding="utf-8")
    print(json.dumps(report,indent=2))

if __name__=="__main__":
    asyncio.run(main())
