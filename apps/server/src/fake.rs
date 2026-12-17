//! Deterministic local adapter. The database is the queue, including after a restart.
use crate::{
    api::{Result, missing},
    commands, connect,
};
use serde_json::{Value, json};
use tokio_postgres::Transaction;

pub struct Output {
    pub name: &'static str,
    pub media: &'static str,
    pub bytes: Vec<u8>,
    summary: &'static str,
}

pub fn output(kind: &str, number: i32) -> Output {
    let first = number == 1;
    if kind == "markdown" {
        let (summary, items) = if first {
            ("Basket comparison", "- Market A — €16\n- Market B — €14")
        } else {
            (
                "Lowest total first",
                "- Market B — €14\n- Market A — €16\n\nChoose Market B to save €2.",
            )
        };
        return Output {
            name: "report.md",
            media: "text/markdown",
            bytes: format!(
                "# Shopping report\n\nFixture basket of apples, rice and tea.\n\n{items}\n"
            )
            .into_bytes(),
            summary,
        };
    }
    let (summary, width) = if first {
        ("Wide sidebar", 240)
    } else {
        ("Narrow sidebar", 132)
    };
    let html = format!(
        r#"<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>Atlas dashboard</title><style>
*{{box-sizing:border-box}} body{{margin:0;display:grid;grid-template-columns:min({width}px,45%) 1fr;font:16px system-ui;color:#18324b;background:#f4f8fc}}
aside{{background:#16334c;color:white;min-height:100vh}}aside,main{{padding:clamp(10px,3vw,32px)}}
p{{color:#99c6df}}h1{{font-size:clamp(18px,4vw,36px)}}details{{padding:18px;border-radius:12px;background:white;margin:12px 0}}summary{{cursor:pointer}}
</style><aside><strong>Atlas</strong><p>Overview</p>Projects</aside><main><small>MONDAY · WEEK 12</small><h1>Overview</h1>
<details open><summary>Launch checklist</summary><br><label><input type="checkbox" checked> Copy</label><br><label><input type="checkbox"> Palette</label></details>
<details><summary>Upcoming</summary><br>Friday · Team demo</details></main></html>"#
    );
    Output {
        name: "index.html",
        media: "text/html",
        summary,
        bytes: html.into_bytes(),
    }
}

pub async fn drain() -> crate::Result<()> {
    let c = connect().await?;
    for row in c
        .query(
            "SELECT r.id,i.id,i.version
            FROM run r
            JOIN issue i ON i.id=r.issue_id
            WHERE r.state='running' AND r.started_at<=now()-interval '2 seconds'
            ORDER BY r.started_at,r.id",
            &[],
        )
        .await?
    {
        let run: &str = row.get(0);
        let body = json!({"idempotencyKey":run,"expectedVersion":row.get::<_,i32>(2),"runId":run});
        if let Err(e) = commands::submit("specialist", "finish", row.get(1), body).await {
            eprintln!("Fixture run deferred: {e:?}");
        }
    }
    Ok(())
}

pub async fn finish(tx: &Transaction<'_>, id: &str, run: &str) -> Result<()> {
    let row = tx
        .query_opt(
            "SELECT p.key,gen_random_uuid()::text
            FROM run r
            JOIN issue i ON i.id=r.issue_id
            JOIN project p ON p.id=i.project_id
            WHERE r.id=$1 AND i.id=$2 AND r.state='running' AND i.status='in_progress'",
            &[&run, &id],
        )
        .await?
        .ok_or_else(missing)?;
    let revision: &str = row.get(1);
    let (name, kind) = if row.get::<_, &str>(0) == "SHOP" {
        ("Shopping report", "markdown")
    } else {
        ("Dashboard", "html")
    };
    let artifact = tx
        .query_one(
            "INSERT INTO artifact(issue_id,name,kind,current_revision_id) VALUES ($1,$2,$3,$4)
            ON CONFLICT(issue_id,name) DO UPDATE SET
            version=artifact.version+1,current_revision_id=excluded.current_revision_id
            RETURNING id,version",
            &[&id, &name, &kind, &revision],
        )
        .await?;
    let artifact_id: &str = artifact.get(0);
    let number: i32 = artifact.get(1);
    let file = output(kind, number);
    tx.execute(
        "INSERT INTO revision(id, issue_id, artifact_id, number, run_id, producer_id,
                             previous_id, manifest_digest, summary)
            VALUES ($1,$2,$3,$4,$5,'specialist',(SELECT id
            FROM revision
            WHERE artifact_id=$3 AND number=$4-1),sha256($6),$7)",
        &[
            &revision,
            &id,
            &artifact_id,
            &number,
            &run,
            &file.bytes,
            &file.summary,
        ],
    )
    .await?;
    tx.execute(
        "INSERT INTO blob(workspace_id,bytes,media_type) SELECT id,$1,$2
            FROM local_workspace
            ON CONFLICT DO NOTHING",
        &[&file.bytes, &file.media],
    )
    .await?;
    tx.execute(
        "INSERT INTO revision_file(revision_id,name,blob_id) SELECT $1,$2,b.id
            FROM blob b
            JOIN local_workspace w ON w.id=b.workspace_id
            WHERE digest=sha256($3)",
        &[&revision, &file.name, &file.bytes],
    )
    .await?;
    tx.execute(
        "UPDATE run SET state='succeeded',finished_at=clock_timestamp() WHERE id=$1",
        &[&run],
    )
    .await?;
    tx.execute(
        "UPDATE issue SET status='in_review',position=(SELECT max(position)+1
            FROM issue)
            WHERE id=$1",
        &[&id],
    )
    .await?;
    Ok(())
}

pub fn conversations() -> Value {
    json!({
        "coordinator":{"name":"Shorekeeper","online":false},
        "primaryId":"primary",
        "threads":[
            {"id":"primary","kind":"primary","title":"Home","messages":[
                {"role":"owner","text":"What is pending?"},
                {"role":"coordinator","text":"Two layout choices need your review."}
            ]},
            {"id":"layout","kind":"dedicated","title":"Dashboard layout","messages":[
                {"role":"owner","text":"Keep the dashboard compact."},
                {"role":"coordinator","text":"We can narrow the sidebar and simplify the labels."}
            ]}
        ]
    })
}

pub fn decisions() -> Value {
    json!({"decisions":[
        {"id":"d1","threadId":"layout","iteration":1,"issueKey":"WEB-1",
         "action":"Review layout","consequence":"Use the compact layout"},
        {"id":"d2","threadId":"layout","iteration":2,"issueKey":"WEB-1",
         "action":"Shorten labels","consequence":"Use short names in navigation"}
    ]})
}
