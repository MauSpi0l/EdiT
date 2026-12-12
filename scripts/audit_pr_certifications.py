#!/usr/bin/env python3
"""Read-only GitHub PR audit. Requires authenticated gh CLI, Python 3.10+.
Never merges, reruns, modifies PRs, or treats a green workflow as hardware proof.
"""
import argparse, concurrent.futures as cf, csv, datetime as dt, json, os
from pathlib import Path
import re, subprocess, urllib.parse

def api(path, pages=False, raw=False):
    args=["gh","api",path]
    if pages: args += ["--paginate","--slurp"]
    p=subprocess.run(args,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=120)
    if p.returncode:
        raise RuntimeError("GitHub API request failed: "+path+" ("+p.stderr.decode("utf-8","replace")[:500]+")")
    return p.stdout.decode("utf-8","replace") if raw else json.loads(p.stdout)

def classify(main, target, merged, state):
    if main is None or target is None: return "UNKNOWN"
    if main["ahead_by"]==0: return "IN_MAIN"
    if target["ahead_by"]==0: return "IN_CANDIDATE_NOT_MAIN"
    if main["status"]=="ahead": return "AHEAD_NOT_MAIN"
    if not main.get("files") and main.get("ahead_by",0)>0: return "DIVERGED_NO_BRANCH_DIFF_REVIEW"
    return "DIVERGED_REVIEW"

def classify_log(lines):
    s="\n".join(lines).lower()
    if re.search(r"403\s+forbidden|failed to fetch.*inrelease|rate limit|connection timed out|could not resolve host",s):return "INFRASTRUCTURE"
    if re.search(r"error\[e\d+\]|could not compile|parsererror|syntax preflight",s):return "BUILD_OR_SYNTAX"
    if re.search(r"assertionerror|assertion failed|panicked at|test result: failed|expected to contain",s):return "TEST_OR_QUALITY_GATE"
    return "UNCLASSIFIED_FAILURE"

def latest_runs(runs):
    groups={}
    for r in sorted(runs,key=lambda v:(v.get("created_at",""),v["id"],v.get("run_attempt",1)),reverse=True):
        name=r.get("name") or str(r["workflow_id"])
        groups.setdefault(name,[]).append(r)
    # Keep skipped attempts visible without hiding a real executed result.
    return {name:{"latest":rs[0],"latest_executed":next((r for r in rs if r.get("conclusion") not in ("skipped","cancelled","neutral","stale")),None),"history":rs} for name,rs in groups.items()}

def compact_run(r):
    return {k:r.get(k) for k in ("id","name","workflow_id","event","status","conclusion","head_sha","head_branch","run_attempt","created_at","updated_at","html_url")}

def main():
    a=argparse.ArgumentParser()
    a.add_argument("--repo",default="MauSpi0l/EdiT")
    a.add_argument("--candidate-pr",type=int,default=116)
    a.add_argument("--out",type=Path,default=Path("audit-pr-results"))
    a.add_argument("--workers",type=int,default=3)
    a.add_argument("--logs",action="store_true",help="read latest failed job logs; do not save raw logs")
    a.add_argument("--self-test",action="store_true")
    args=a.parse_args()
    if args.self_test:
        assert classify({"ahead_by":0},{"ahead_by":0},False,"open")=="IN_MAIN"
        assert classify({"ahead_by":4},{"ahead_by":0},False,"open")=="IN_CANDIDATE_NOT_MAIN"
        assert classify({"ahead_by":1,"status":"diverged","files":[]},{"ahead_by":1},False,"open")=="DIVERGED_NO_BRANCH_DIFF_REVIEW"
        assert classify_log(["403 Forbidden"])=="INFRASTRUCTURE"
        assert classify_log(["AssertionError: gate"])=="TEST_OR_QUALITY_GATE"
        runs=[{"id":1,"name":"test","conclusion":"success"},{"id":2,"name":"test","conclusion":"skipped"}]
        assert latest_runs(runs)["test"]["latest_executed"]["id"]==1
        print("audit classifier self-test passed");return
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+",args.repo):raise ValueError("Invalid repo")
    prefix="repos/"+args.repo
    repo=api(prefix);branch=repo["default_branch"]
    main_sha=api(prefix+"/git/ref/heads/"+urllib.parse.quote(branch,safe=""))["object"]["sha"]
    candidate=api(prefix+"/pulls/"+str(args.candidate_pr))["head"]["sha"]
    prs=[p for page in api(prefix+"/pulls?state=all&sort=created&direction=asc&per_page=100",pages=True) for p in page]
    args.out.mkdir(parents=True,exist_ok=True)
    def compare(base,head):
        r=api(prefix+"/compare/"+base+"..."+head)
        files=r.get("files",[])
        return {"status":r["status"],"ahead_by":r["ahead_by"],"behind_by":r["behind_by"],"merge_base":r["merge_base_commit"]["sha"],"files":[f["filename"] for f in files],"file_list_may_be_truncated":len(files)>=300}
    def read_one(p):
        n=p["number"];head=p["head"]["sha"];merged=bool(p.get("merged_at"))
        row={"number":n,"title":p["title"],"url":p["html_url"],"state":p["state"],"draft":p["draft"],"reported_merged":merged,"head":p["head"]["ref"],"head_sha":head,"base":p["base"]["ref"],"base_sha":p["base"]["sha"],"merge_commit_sha":p.get("merge_commit_sha"),"errors":[]}
        for key,base in [("main_comparison",main_sha),("candidate_comparison",candidate)]:
            try:row[key]=compare(base,head)
            except Exception as e:row[key]=None;row["errors"].append(str(e))
        row["classification"]=classify(row["main_comparison"],row["candidate_comparison"],merged,p["state"])
        if merged and row["classification"]!="IN_MAIN" and p.get("merge_commit_sha"):
            try:row["merge_commit_main_comparison"]=compare(main_sha,p["merge_commit_sha"])
            except Exception as e:row["errors"].append(str(e))
        try:
            pages=api(prefix+"/actions/runs?head_sha="+head+"&per_page=100",pages=True)
            runs=[compact_run(r) for page in pages for r in page["workflow_runs"] if r["head_sha"]==head]
            row["workflow_groups"]=latest_runs(runs)
            row["failed_jobs"]=[]
            for group in row["workflow_groups"].values():
                r=group["latest_executed"]
                if not r or r["conclusion"]!="failure":continue
                for page in api(prefix+"/actions/runs/"+str(r["id"])+"/jobs?filter=latest&per_page=100",pages=True):
                    for j in page["jobs"]:
                        if j["conclusion"]!="failure":continue
                        steps=[v["name"] for v in j.get("steps",[]) if v.get("conclusion")=="failure"]
                        failure={"workflow":r["name"],"run_id":r["id"],"job_id":j["id"],"job":j["name"],"url":j["html_url"],"failed_steps":steps}
                        if args.logs:
                            try:
                                log=api(prefix+"/actions/jobs/"+str(j["id"])+"/logs",raw=True)
                                patterns=r"AssertionError|assertion failed|panicked at|error\[E\d+\]|could not compile|##\[error\]|403 Forbidden|Failed to fetch|ParserError"
                                excerpt=[x[:600] for x in log.splitlines() if re.search(patterns,x,re.I)][-12:]
                                failure["category"]=classify_log(steps+excerpt);failure["excerpt"]=excerpt
                            except Exception as e:failure["log_unavailable"]=str(e)
                        row["failed_jobs"].append(failure)
        except Exception as e:row["errors"].append(str(e))
        return row
    receipt={"repository":args.repo,"observed_at":dt.datetime.now(dt.timezone.utc).isoformat(),"main_sha":main_sha,"candidate_sha":candidate,"candidate_pr":args.candidate_pr,"scope":"PR metadata, commit ancestry, exact-head workflow metadata and latest failed jobs. Workflow checkout may differ from head; inspect job log before certifying. No hardware or production qualification implied.","expected_pr_count":len(prs),"rows":[]}
    def checkpoint():
        receipt["rows"].sort(key=lambda r:r["number"])
        tmp=args.out/"audit.tmp"
        tmp.write_text(json.dumps(receipt,indent=2,ensure_ascii=False),encoding="utf-8")
        tmp.replace(args.out/"audit.json")
    with cf.ThreadPoolExecutor(max_workers=max(1,min(args.workers,4))) as pool:
        for f in cf.as_completed([pool.submit(read_one,p) for p in prs]):
            r=f.result();receipt["rows"].append(r);checkpoint()
            print("#"+str(r["number"]),r["classification"],"errors",len(r["errors"]),flush=True)
    fields=["number","title","state","reported_merged","classification","head_sha","base","main_ahead","candidate_ahead","failed_workflows","pending_workflows","no_executed_workflow","errors","url"]
    with (args.out/"audit.csv").open("w",newline="",encoding="utf-8-sig") as f:
        w=csv.DictWriter(f,fieldnames=fields);w.writeheader()
        for r in receipt["rows"]:
            g=r.get("workflow_groups",{})
            v={k:r.get(k) for k in fields if k in r}
            v.update(main_ahead=(r["main_comparison"] or {}).get("ahead_by"),candidate_ahead=(r["candidate_comparison"] or {}).get("ahead_by"),failed_workflows="; ".join(k for k,x in g.items() if x["latest_executed"] and x["latest_executed"]["conclusion"]=="failure"),pending_workflows="; ".join(k for k,x in g.items() if x["latest"]["status"]!="completed"),no_executed_workflow=not any(x["latest_executed"] and x["latest_executed"]["conclusion"]=="success" for x in g.values()),errors="; ".join(r["errors"]))
            w.writerow(v)
    receipt["complete"]=len(receipt["rows"])==len(prs) and not any(r["errors"] for r in receipt["rows"])
    checkpoint()
    if not receipt["complete"]:raise SystemExit("Audit incomplete; inspect retained receipts")
if __name__=="__main__":main()
