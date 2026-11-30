/**
 * ConnectionDialog：连接数据库模态框（原 /data/connections 独立页迁入）。
 * 外部数据库凭证登记（加密存储；本期仅注册不导入）+ 已登记连接列表与删除。
 */
import { useCallback, useEffect, useState } from "react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { facAddConnection, facListConnections, facRemoveConnection } from "@/lib/data";
import { ProjectSelect, useFacProject } from "@/pages/data/project-select";
import type { ConnectionDto, NewConnection, SecretState } from "@/types/data";

/** 预设服务商（端口随 kind 联动，避免手填错端口） */
const PROVIDERS: { kind: string; label: string; defaultPort: number }[] = [
  { kind: "postgres", label: "PostgreSQL", defaultPort: 5432 },
  { kind: "mysql", label: "MySQL", defaultPort: 3306 },
  { kind: "sqlite", label: "SQLite", defaultPort: 0 },
];

/** 凭证状态文案 */
const SECRET_STATE_LABELS: Record<SecretState, string> = {
  ok: "凭证正常",
  broken: "凭证失效（需重新录入）",
};

const EMPTY_FORM: NewConnection = { kind: "postgres", host: "", port: 5432, database: "", user: "", secret: "" };

export function ConnectionDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  const { workspace, options, select } = useFacProject();
  const [connections, setConnections] = useState<ConnectionDto[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<NewConnection>(EMPTY_FORM);
  /** 删除确认目标（null = 关闭确认框） */
  const [removeTarget, setRemoveTarget] = useState<ConnectionDto | null>(null);

  const refresh = useCallback(async (ws: string) => {
    setBusy(true);
    setError(null);
    try {
      setConnections(await facListConnections(ws));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    if (open && workspace) void refresh(workspace);
  }, [open, workspace, refresh]);

  const submitAdd = async () => {
    if (!workspace) return;
    setBusy(true);
    setError(null);
    try {
      await facAddConnection(workspace, form);
      setForm(EMPTY_FORM);
      await refresh(workspace);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const confirmRemove = async () => {
    if (!workspace || !removeTarget) return;
    setBusy(true);
    setError(null);
    try {
      await facRemoveConnection(workspace, removeTarget.id);
      setRemoveTarget(null);
      await refresh(workspace);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setRemoveTarget(null);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>连接数据库</DialogTitle>
            <DialogDescription>
              登记外部数据库连接凭证（AES-256-GCM 加密存储于 .fac/origin/connections.json）；本期仅登记，外部库导入下一期开放。
            </DialogDescription>
          </DialogHeader>

          <div className="flex flex-col gap-3 py-1">
            {options.length > 1 && (
              <label className="flex flex-col gap-1 text-xs text-muted-foreground">
                目标项目
                <ProjectSelect options={options} workspace={workspace} onSelect={select} />
              </label>
            )}

            <div className="grid grid-cols-[max-content_1fr] items-center gap-x-3 gap-y-2 text-sm">
              <label htmlFor="conn-kind" className="text-xs text-muted-foreground">
                类型
              </label>
              <select
                id="conn-kind"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.kind}
                onChange={(e) => {
                  const provider = PROVIDERS.find((p) => p.kind === e.target.value) ?? PROVIDERS[0];
                  setForm((f) => ({ ...f, kind: provider.kind, port: provider.defaultPort }));
                }}
              >
                {PROVIDERS.map((p) => (
                  <option key={p.kind} value={p.kind}>
                    {p.label}
                  </option>
                ))}
              </select>
              <label htmlFor="conn-host" className="text-xs text-muted-foreground">
                主机
              </label>
              <input
                id="conn-host"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.host}
                onChange={(e) => setForm((f) => ({ ...f, host: e.target.value }))}
                placeholder="localhost"
              />
              <label htmlFor="conn-port" className="text-xs text-muted-foreground">
                端口
              </label>
              <input
                id="conn-port"
                type="number"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.port}
                onChange={(e) => setForm((f) => ({ ...f, port: Number(e.target.value) }))}
              />
              <label htmlFor="conn-database" className="text-xs text-muted-foreground">
                数据库
              </label>
              <input
                id="conn-database"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.database}
                onChange={(e) => setForm((f) => ({ ...f, database: e.target.value }))}
              />
              <label htmlFor="conn-user" className="text-xs text-muted-foreground">
                用户
              </label>
              <input
                id="conn-user"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.user}
                onChange={(e) => setForm((f) => ({ ...f, user: e.target.value }))}
              />
              <label htmlFor="conn-secret" className="text-xs text-muted-foreground">
                密码
              </label>
              <input
                id="conn-secret"
                type="password"
                className="h-8 rounded-lg border border-border bg-background px-2 text-sm outline-none focus-visible:border-ring"
                value={form.secret ?? ""}
                onChange={(e) => setForm((f) => ({ ...f, secret: e.target.value }))}
                placeholder="SQLite 可留空"
              />
            </div>

            {error && (
              <p className="rounded-lg border border-destructive/40 bg-destructive/10 px-3 py-2 text-sm text-destructive">
                {error}
              </p>
            )}
          </div>

          <DialogFooter>
            <Button variant="ghost" onClick={() => onOpenChange(false)} disabled={busy}>
              关闭
            </Button>
            <Button onClick={() => void submitAdd()} disabled={busy || !workspace || !form.host || !form.database}>
              {busy ? "保存中…" : "保存"}
            </Button>
          </DialogFooter>

          <div className="flex flex-col gap-2 border-t border-border pt-3">
            <p className="text-xs font-medium text-muted-foreground">已登记连接</p>
            {connections.length === 0 ? (
              <p className="text-xs text-muted-foreground">{busy ? "加载中…" : "暂无登记连接。"}</p>
            ) : (
              connections.map((c) => (
                <div key={c.id} className="flex items-center justify-between gap-3">
                  <div className="flex min-w-0 items-center gap-2 text-xs">
                    <span className="rounded bg-muted px-1.5 py-0.5 text-muted-foreground">{c.kind}</span>
                    <span className="truncate">
                      {c.user}@{c.host}:{c.port}/{c.database}
                    </span>
                    <span className={c.secretState === "ok" ? "text-muted-foreground" : "text-destructive"}>
                      {SECRET_STATE_LABELS[c.secretState]}
                    </span>
                  </div>
                  <Button variant="destructive" size="sm" onClick={() => setRemoveTarget(c)}>
                    删除
                  </Button>
                </div>
              ))
            )}
          </div>
        </DialogContent>
      </Dialog>

      <AlertDialog open={removeTarget !== null} onOpenChange={(o) => !o && setRemoveTarget(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              删除连接 {removeTarget?.user}@{removeTarget?.host}？
            </AlertDialogTitle>
            <AlertDialogDescription>将删除加密凭证文件与登记项；不影响远端数据库本身。</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <AlertDialogAction onClick={() => void confirmRemove()}>删除</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
