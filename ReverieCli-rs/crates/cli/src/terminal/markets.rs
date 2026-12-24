use super::{Tui, display_text};
use reverie_core::Result;
use reverie_protocol::Reply;
use serde_json::{Value, json};

fn market_empty_notice(
    total: Option<u64>,
    item_count: Option<usize>,
    query_is_filtered: bool,
    source_id: &str,
) -> Option<String> {
    match item_count {
        None => Some(
            "Cached market entries unavailable: the response did not contain an entry list.".into(),
        ),
        Some(0) if total == Some(0) && query_is_filtered => {
            Some("No cached entries match this search.".into())
        }
        Some(0) if total == Some(0) => Some(format!(
            "No cached entries. Refresh an enabled source with /markets refresh {source_id}"
        )),
        Some(0) if total.is_some() => Some("No cached entries on this page.".into()),
        Some(0) => Some("No entries were returned for this page; the total is unavailable.".into()),
        Some(_) => None,
    }
}

fn market_cache_page_hint(source_id: &str, offset: u64, filtered: bool) -> String {
    if filtered {
        // The offset belongs to the filtered list. Keep the search private.
        format!(
            "Next cache page for this search: repeat /markets search with the same source and query, using offset {offset}."
        )
    } else {
        format!("Next cache page: /markets show {source_id} {offset}")
    }
}

impl Tui {
    pub(super) fn print_market_reply(&mut self, reply: &Reply) -> Result<()> {
        if reply.kind == "error" {
            return self
                .screen
                .print(&display_text(
                    reply.fields["error"]
                        .as_str()
                        .unwrap_or("Marketplace operation failed."),
                ))
                .map_err(Into::into);
        }
        self.print_market_entries(&json!(reply.fields), false)
    }

    fn print_market_entries(&mut self, response: &Value, query_is_filtered: bool) -> Result<()> {
        let source = &response["source"];
        let mut lines = vec![
            format!(
                "Market catalog: {} · {} cached entries · offset {}",
                source["name"].as_str().unwrap_or_default(),
                response["total"],
                response["offset"]
            ),
            format!(
                "Source: {} · {}",
                source["id"].as_str().unwrap_or_default(),
                source["status"].as_str().unwrap_or_default()
            ),
        ];
        if let Some(commit) = source["source_commit"]
            .as_str()
            .filter(|value| !value.is_empty())
        {
            lines.push(format!("Git commit: {commit}"));
        }
        if let Some(hash) = source["content_sha256"]
            .as_str()
            .filter(|value| !value.is_empty())
        {
            lines.push(format!("Catalog SHA-256: {hash}"));
        }
        if let Some(error) = source["error"].as_str().filter(|value| !value.is_empty()) {
            lines.push(format!("Refresh error: {error}"));
        }
        let entries = response["items"].as_array();
        for entry in entries.into_iter().flatten() {
            lines.push(format!(
                "{} · {} · {}\n  {}",
                entry["name"].as_str().unwrap_or_default(),
                entry["version"].as_str().unwrap_or_default(),
                entry["source_kind"].as_str().unwrap_or_default(),
                entry["description"].as_str().unwrap_or_default()
            ));
        }
        if let Some(offset) = response["next_offset"].as_u64() {
            lines.push(market_cache_page_hint(
                source["id"].as_str().unwrap_or_default(),
                offset,
                query_is_filtered,
            ));
        }
        if source["next_cursor"]
            .as_str()
            .is_some_and(|cursor| !cursor.is_empty())
        {
            lines.push(format!(
                "Next remote page: /markets more {}",
                source["id"].as_str().unwrap_or_default()
            ));
        }
        if let Some(notice) = market_empty_notice(
            response["total"].as_u64(),
            entries.map(Vec::len),
            query_is_filtered,
            source["id"].as_str().unwrap_or_default(),
        ) {
            lines.push(notice);
        }
        self.screen.print(&display_text(&lines.join("\n")))?;
        Ok(())
    }

    pub(super) async fn markets_command(&mut self, args: &[String]) -> Result<()> {
        match args.first().map(String::as_str).unwrap_or("list") {
            "list"|"status"=>{
                let response=self.request("listMarkets",json!({})).await?;
                let sources=&response["markets"]["sources"];
                let mut lines=vec![format!("Markets: {} sources",sources.as_array().map_or(0,Vec::len))];
                for source in sources.as_array().into_iter().flatten() {
                    lines.push(format!("{} · {} · {} · {} entries\n  {}\n  {}",source["id"].as_str().unwrap_or_default(),source["name"].as_str().unwrap_or_default(),source["status"].as_str().unwrap_or_default(),source["entry_count"],source["kind"].as_str().unwrap_or_default(),source["location"].as_str().unwrap_or_default()));
                }
                self.screen.print(&display_text(&lines.join("\n")))?;
            }
            "add"=>{
                let kind=args.get(1).ok_or("Use /markets add <git|manifest|directory|mcp_registry> <name> <location> [manifest-path]. Quote names and paths containing spaces.")?;
                if !["git","manifest","directory","mcp_registry"].contains(&kind.as_str()) {return Err("Choose git, manifest, directory or mcp_registry.".into());}
                let name=args.get(2).ok_or("Supply a quoted market name.")?;
                let location=args.get(3).ok_or("Supply its URL or local directory.")?;
                let response=self.request("addMarket",json!({"kind":kind,"name":name,"location":location,"manifest_path":args.get(4)})).await?;
                self.screen.print(&display_text(&format!("Market added: {}\n{}",response["source"]["id"].as_str().unwrap_or_default(),response["source"]["name"].as_str().unwrap_or_default())))?;
            }
            "show"|"search"=>{
                let id=args.get(1).ok_or("Supply a source ID from /markets list.")?;
                let searching=args[0]=="search";
                let query=if searching {args.get(2).ok_or("Supply a quoted search query.")?.as_str()}else{""};
                let offset=args.get(if searching{3}else{2}).map(|value|value.parse::<usize>()).transpose()?.unwrap_or(0);
                let response=self.request("queryMarket",json!({"market_id":id,"query":query,"offset":offset,"limit":30})).await?;
                self.print_market_entries(&response, !query.trim().is_empty())?;
            }
            "refresh"|"more"=>{
                if self.background.is_some() {return Err("A background operation is active. Stop it before refreshing another source.".into());}
                let id=args.get(1).ok_or("Supply a source ID from /markets list.")?;
                let cursor=if args[0]=="more" {
                    let response=self.request("listMarkets",json!({})).await?;
                    response["markets"]["sources"].as_array().and_then(|sources|sources.iter().find(|source|source["id"]==id.as_str())).and_then(|source|source["next_cursor"].as_str()).filter(|value|!value.is_empty()).ok_or("No next remote cursor is available.")?.to_owned()
                }else{String::new()};
                let pending=self.host.begin_market_refresh(&json!({"market_id":id,"cursor":cursor}))?;
                let host=self.host.clone();
                self.background_id=format!("market:{id}");
                self.background=Some(tokio::spawn(async move {host.complete_market_refresh(json!("terminal-market"),pending).await}));
                self.status=format!("Refreshing market {id} · /markets stop");
            }
            "stop"=>{
                if !self.background_id.starts_with("market:") {return Err("No marketplace refresh is active in this terminal.".into());}
                self.stop_context_operation().await?;
            }
            "enable"|"disable"|"remove"=>{
                let id=args.get(1).ok_or("Supply a source ID from /markets list.")?;
                let operation=args[0].as_str();
                let response=if operation=="remove" {self.request("removeMarket",json!({"market_id":id})).await?}else{self.request("setMarketEnabled",json!({"market_id":id,"enabled":operation=="enable"})).await?};
                let retained=response["markets"]["sources"].as_array().is_some_and(|sources|sources.iter().any(|source|source["id"]==id.as_str()));
                let state=if operation=="enable" {"enabled"}else if operation=="remove"&&!retained {"removed"}else{"disabled"};
                self.screen.print(&display_text(&format!("Market {state}: {id}")))?;
            }
            "help"=>self.screen.print("/markets list\n/markets add <git|manifest|directory|mcp_registry> <name> <location> [manifest-path]\n/markets show <id> [offset] · search <id> <query> [offset]\n/markets refresh <id> · more <id> · stop\n/markets enable <id> · disable <id> · remove <id>\nQuote names and paths containing spaces. Catalog reads do not execute installers or grant trust.")?,
            _=>return Err("Unknown market command. Use /markets help.".into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod market_cache_page_hint_tests {
    use super::market_cache_page_hint;

    #[test]
    fn a_filtered_next_offset_is_never_presented_as_an_unfiltered_catalog_page() {
        assert_eq!(
            market_cache_page_hint("market-a", 30, true),
            "Next cache page for this search: repeat /markets search with the same source and query, using offset 30."
        );
    }

    #[test]
    fn an_unfiltered_catalog_keeps_its_source_and_exact_offset() {
        assert_eq!(
            market_cache_page_hint("market-a", 60, false),
            "Next cache page: /markets show market-a 60"
        );
    }

    #[test]
    fn filtered_guidance_does_not_interpolate_source_or_query_text() {
        let hint = market_cache_page_hint("fixture-source", 90, true);
        assert_eq!(hint, market_cache_page_hint("another-source", 90, true));
        assert!(hint.contains("offset 90"));
        assert!(!hint.contains("/markets show") && !hint.contains("fixture-source"));
    }
}

#[cfg(test)]
mod market_empty_notice_tests {
    use super::market_empty_notice;

    #[test]
    fn zero_search_matches_does_not_suggest_refreshing_the_source() {
        let text = market_empty_notice(Some(0), Some(0), true, "fixture").unwrap();
        assert_eq!(text, "No cached entries match this search.");
        assert!(!text.contains("/markets refresh"));
    }

    #[test]
    fn valid_empty_unfiltered_catalog_keeps_the_existing_refresh_guidance() {
        let text = market_empty_notice(Some(0), Some(0), false, "fixture").unwrap();
        assert!(text.ends_with("Refresh an enabled source with /markets refresh fixture"));
        assert!(!text.contains("match"));
    }

    #[test]
    fn missing_list_and_an_empty_page_of_nonzero_results_are_distinct() {
        assert_eq!(
            market_empty_notice(Some(0), None, true, "fixture").as_deref(),
            Some("Cached market entries unavailable: the response did not contain an entry list.")
        );
        assert_eq!(
            market_empty_notice(Some(5), Some(0), true, "fixture").as_deref(),
            Some("No cached entries on this page.")
        );
        assert_eq!(
            market_empty_notice(None, Some(0), false, "fixture").as_deref(),
            Some("No entries were returned for this page; the total is unavailable.")
        );
    }

    #[test]
    fn a_page_with_entries_has_no_empty_notice() {
        assert_eq!(market_empty_notice(Some(5), Some(2), true, "fixture"), None);
        assert_eq!(
            market_empty_notice(Some(5), Some(2), false, "fixture"),
            None
        );
    }
}
