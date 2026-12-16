import { useCallback, useEffect, useState } from "react";
import { call, channelAvailable } from "./api";

/// One shared agent the account holds (`shared_agents.list`). The service's
/// chat session id and revision counters never cross the bridge, so this page
/// has nothing to send anywhere: it reads the catalog and creates nothing.
type Agent = {
  id: string;
  name: string;
  description: string;
  state: string;
  avatar: string;
  accent: string;
  created_at_ms: number;
};

/// The Shared Agents catalog the app reads once per press: the capability
/// answer first, then the bounded listing, exactly as the Mac client reads it.
type SharedAgents = {
  ok: boolean;
  supported: boolean;
  version: number;
  features: string[];
  agents: Agent[];
};

/// One scope item: what kind of thing the agent can reach, and how.
type ScopeItem = { kind: string; mode: string; name: string; summary: string };

/// One agent's definition: its instructions and the exact scope it reaches.
/// Read-only; the share flow needs this scope review before it can exist.
type Definition = {
  ok: boolean;
  shared_agent_id: string;
  instructions: string;
  scope: ScopeItem[];
  capability_count: number;
};

/// One share of an agent: the service's handle, its state word and when it was
/// created. Read-only here; creating or revoking stays on the service.
type Share = { id: string; state: string; created_at_ms: number };

/// One agent's shares (`shared_agents.shares`). `definition_locked` is the
/// service saying the definition cannot change while shares exist.
type Shares = {
  ok: boolean;
  shared_agent_id: string;
  definition_locked: boolean;
  can_create_share: boolean | null;
  has_more: boolean;
  shares: Share[];
};

const stateWords = (state: string): string =>
  state === "archived" ? "Archived" : "Running";

export function SharedAgents() {
  const [data, setData] = useState<SharedAgents | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [openId, setOpenId] = useState<string | null>(null);
  const [definition, setDefinition] = useState<Definition | null>(null);
  const [definitionError, setDefinitionError] = useState<string | null>(null);
  const [reading, setReading] = useState(false);
  const [sharesFor, setSharesFor] = useState<string | null>(null);
  const [shares, setShares] = useState<Shares | null>(null);
  const [sharesError, setSharesError] = useState<string | null>(null);
  const [sharesBusy, setSharesBusy] = useState(false);

  // One read per press, the same rule the other pages keep: opening the page
  // reads once, and Refresh is the only other read. Nothing here writes.
  const refresh = useCallback(async () => {
    if (!channelAvailable()) {
      setError("The app's command channel is not available in this window.");
      return;
    }
    setBusy(true);
    try {
      const answer = await call<SharedAgents>("shared_agents.refresh", 40_000);
      setData(answer);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // One definition read per row press. Pressing the open row closes it without
  // a read; pressing another reads that row's own id, never an invented one.
  const open = useCallback(
    async (id: string) => {
      if (openId === id) {
        setOpenId(null);
        setDefinition(null);
        setDefinitionError(null);
        return;
      }
      setOpenId(id);
      setDefinition(null);
      setDefinitionError(null);
      setReading(true);
      try {
        const answer = await call<Definition>("shared_agents.definition", 40_000, {
          agent_id: id,
        });
        setDefinition(answer);
      } catch (failure) {
        setDefinitionError(failure instanceof Error ? failure.message : String(failure));
      } finally {
        setReading(false);
      }
    },
    [openId],
  );

  // Shares are read on purpose, one press at a time, for the row that asked.
  const openShares = async (id: string) => {
    if (sharesFor === id) {
      setSharesFor(null);
      setShares(null);
      setSharesError(null);
      return;
    }
    setSharesFor(id);
    setShares(null);
    setSharesError(null);
    setSharesBusy(true);
    try {
      setShares(await call<Shares>("shared_agents.shares", 40_000, { agent_id: id }));
    } catch (failure) {
      setSharesError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setSharesBusy(false);
    }
  };

  const agents = data?.agents ?? [];

  return (
    <div className="page">
      <div className="top">
        <h1 className="title">Shared Agents</h1>
        <span className="count">
          {data && data.supported ? `${agents.length}` : ""}
        </span>
        <button className="refresh" onClick={() => void refresh()} disabled={busy}>
          {busy ? "Reading…" : "Refresh"}
        </button>
      </div>

      {error && <div className="banner">Command failed: {error}</div>}

      {!data ? (
        <div className="empty">
          {busy
            ? "Reading the account's Shared Agents…"
            : "The catalog has not been read yet. Press Refresh — nothing here claims the page is empty."}
        </div>
      ) : !data.supported ? (
        <div className="section">
          This account's Muse does not offer Shared Agents yet.
        </div>
      ) : (
        <>
          <div className="section">
            {agents.length === 0
              ? "This account holds no shared agents yet."
              : `${agents.length} shared ${agents.length === 1 ? "agent" : "agents"}.`}
          </div>
          {agents.length > 0 && (
            <div className="rows">
              {agents.map((agent) => (
                <div key={agent.id} className="goal">
                  <div className="goal-words">
                    <h3>{agent.name}</h3>
                    <p className="goal-body">
                      {agent.description === "" ? "No description." : agent.description}
                    </p>
                    <p className="note">{stateWords(agent.state)}</p>
                  </div>
                  <button
                    className="inline-button"
                    onClick={() => void open(agent.id)}
                    disabled={reading && openId === agent.id}
                  >
                    {openId === agent.id ? "Hide scope" : "Show scope"}
                  </button>
                  <button
                    className="inline-button"
                    onClick={() => void openShares(agent.id)}
                    disabled={sharesBusy && sharesFor === agent.id}
                  >
                    {sharesFor === agent.id ? "Hide shares" : "Shares"}
                  </button>
                  {sharesFor === agent.id && (
                    <div className="shared-agent-shares">
                      {sharesBusy && <div className="empty">Reading the shares…</div>}
                      {sharesError && (
                        <div className="banner">Shares failed: {sharesError}</div>
                      )}
                      {shares && (
                        <>
                          {shares.shares.length === 0 ? (
                            <div className="empty">Nothing is shared yet.</div>
                          ) : (
                            <ul className="shared-agent-scope">
                              {shares.shares.map((share) => (
                                <li key={share.id}>
                                  <span className="note">{share.state}</span>{" "}
                                  {new Date(share.created_at_ms).toLocaleDateString()}
                                </li>
                              ))}
                            </ul>
                          )}
                          {shares.definition_locked && (
                            <p className="note">
                              The definition cannot change while shares exist.
                            </p>
                          )}
                          {shares.can_create_share === false && (
                            <p className="note">
                              Creating a share is not available for this account.
                            </p>
                          )}
                          {shares.has_more && (
                            <p className="note">More shares exist than are listed.</p>
                          )}
                        </>
                      )}
                    </div>
                  )}
                  {openId === agent.id && (
                    <div className="shared-agent-definition">
                      {reading && <div className="empty">Reading the definition…</div>}
                      {definitionError && (
                        <div className="banner">Definition failed: {definitionError}</div>
                      )}
                      {definition && (
                        <>
                          <h4>Instructions</h4>
                          <pre className="preview">
                            {definition.instructions === ""
                              ? "No durable instructions."
                              : definition.instructions}
                          </pre>
                          <h4>Scope</h4>
                          {definition.scope.length === 0 ? (
                            <div className="empty">
                              This agent's definition reaches nothing yet.
                            </div>
                          ) : (
                            <ul className="shared-agent-scope">
                              {definition.scope.map((item, index) => (
                                <li key={`${item.kind}:${item.name}:${index}`}>
                                  <span className="note">{item.kind}</span> {item.name}
                                  {item.mode === "" ? "" : ` (${item.mode})`}
                                  {item.summary === "" ? "" : ` — ${item.summary}`}
                                </li>
                              ))}
                            </ul>
                          )}
                          {definition.capability_count > 0 && (
                            <p className="note">
                              {definition.capability_count} named{" "}
                              {definition.capability_count === 1
                                ? "capability"
                                : "capabilities"}{" "}
                              attached to this agent.
                            </p>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
          <div className="empty">
            This page reads the catalog and one definition at a time. Creating,
            editing and sharing a shared agent stay on the service until this
            client can show the exact scope a share would grant.
          </div>
        </>
      )}
    </div>
  );
}
