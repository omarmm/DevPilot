import { beforeEach, describe, expect, it } from "vitest";
import { render as baseRender, screen, waitFor } from "@testing-library/react";
import type { ReactElement } from "react";
import { TaskProvider } from "../lib/tasks";
import userEvent from "@testing-library/user-event";
import { GitSsh } from "../features/GitSsh";
import type { Backend } from "../lib/ipc";
import { setBackend } from "../lib/ipc";
import { createMockBackend } from "../lib/mock";
import { resetQueryCache } from "../lib/query";
import type { GitSnapshot, ProfileStatus, SshDiagnosticsSnapshot } from "../lib/types";

const render = (ui: ReactElement) => baseRender(<TaskProvider>{ui}</TaskProvider>);

const HOME = "/home/dev";

const profile = (overrides: Partial<ProfileStatus> = {}): ProfileStatus => ({
  id: "p-personal",
  name: "Personal",
  gitName: "Dev Example",
  email: "dev@example.com",
  host: "github.com",
  username: "dev-example",
  auth: "ssh",
  hostAlias: "github-personal",
  keyPath: `${HOME}/.ssh/id_ed25519_personal`,
  keyPathExpanded: `${HOME}/.ssh/id_ed25519_personal`,
  privateKeyPresent: true,
  publicKey: "ssh-ed25519 AAAAC3test dev@example.com",
  authStatus: { health: "ok", label: "SSH key ready", detail: "Key pair present." },
  assignedWorkspaces: [`${HOME}/Projects/personal`],
  validationErrors: [],
  configFile: `${HOME}/.config/linux-work-setup/git-profiles/p-personal.gitconfig`,
  configFileExists: true,
  configFileReadable: true,
  fileUserName: "Dev Example",
  fileUserEmail: "dev@example.com",
  isDuplicateIdentity: false,
  health: "ok",
  label: "SSH key ready",
  ...overrides,
});

const snapshot = (overrides: Partial<GitSnapshot> = {}): GitSnapshot => ({
  gitAvailable: true,
  ghAvailable: true,
  sshAvailable: true,
  sshKeygenAvailable: true,
  invalidProfileEntries: 1,
  managedGitconfig: true,
  managedSshConfig: true,
  globalUserName: "Global Dev",
  globalUserEmail: "global@example.com",
  globalIncludes: [
    {
      condition: `gitdir:${HOME}/Projects/work/**`,
      includePath: `${HOME}/.config/linux-work-setup/git-profiles/p-work.gitconfig`,
      profileId: "p-work",
      exists: true,
      readable: true,
      userName: "Dev Example",
      userEmail: "dev@company.example",
      health: "ok",
      label: "Include readable",
    },
  ],
  profiles: [
    profile(),
    profile({
      id: "p-work",
      name: "Work",
      email: "dev@company.example",
      username: "dev-company",
      auth: "https",
      hostAlias: "",
      keyPath: "",
      keyPathExpanded: null,
      privateKeyPresent: false,
      publicKey: null,
      authStatus: { health: "attention", label: "Signed in, inactive", detail: "dev-company is saved but inactive." },
      assignedWorkspaces: [`${HOME}/Projects/work`],
      configFile: `${HOME}/.config/linux-work-setup/git-profiles/p-work.gitconfig`,
      health: "attention",
      label: "Signed in, inactive",
    }),
    profile({
      id: "p-broken",
      name: "Broken",
      email: "not-an-email",
      username: "dev-broken",
      auth: "https",
      hostAlias: "",
      keyPath: "",
      keyPathExpanded: null,
      privateKeyPresent: false,
      publicKey: null,
      authStatus: { health: "missing", label: "Not signed in", detail: "No login." },
      assignedWorkspaces: [],
      validationErrors: ["Commit email must look like name@example.com."],
      configFileExists: false,
      configFileReadable: false,
      fileUserName: null,
      fileUserEmail: null,
      health: "error",
      label: "Invalid profile",
    }),
  ],
  sshConfig: {
    present: true,
    readable: true,
    health: "attention",
    label: "Configuration warnings",
    detail: "1 warning(s)",
    warnings: ["~/.ssh/config:9: unsupported option `Frobnicate` ignored"],
    omittedWarnings: 3,
    globalOptions: ["User global-user (~/.ssh/config)"],
    limitations: ["Values are read from the configuration files as written; DevPilot does not run OpenSSH to resolve the effective configuration."],
    aliases: [
      {
        alias: "github-personal",
        hostName: "github.com",
        user: "git",
        port: 22,
        identityFiles: [{ path: `${HOME}/.ssh/id_ed25519_personal`, exists: true, isSymlink: false, permissions: 384 }],
        proxyJump: null,
        source: "~/.ssh/config",
        isPattern: false,
        valuesSource: "parsed",
        hasProxyCommand: true,
        hasNegatedPatterns: false,
        includeCondition: null,
        health: "ok",
        label: "Parsed",
        detail: "Values as written in this Host block.",
      },
      {
        alias: "*.example.com",
        hostName: null,
        user: "wildcarduser",
        port: null,
        identityFiles: [],
        proxyJump: null,
        source: "~/.ssh/config",
        isPattern: true,
        valuesSource: "parsed",
        hasProxyCommand: false,
        hasNegatedPatterns: true,
        includeCondition: null,
        health: "unknown",
        label: "Wildcard pattern",
        detail: "Pattern entry, not a concrete host.",
      },
    ],
  },
  sshKeys: [
    {
      filename: "id_ed25519_personal.pub",
      keyType: "ssh-ed25519",
      fingerprint: "SHA256:edtest123",
      comment: "dev@example.com",
      permissions: 420,
      referencedBySshConfig: true,
      privateKeyPresent: true,
      health: "ok",
      label: "Public key valid",
      detail: "Public key parsed successfully.",
    },
    {
      filename: "id_rsa_old.pub",
      keyType: "ssh-rsa",
      fingerprint: "SHA256:rsatest456",
      comment: "old@example.com",
      permissions: 420,
      referencedBySshConfig: false,
      privateKeyPresent: false,
      health: "attention",
      label: "Private key missing",
      detail: "No matching private key file exists next to this public key.",
    },
  ],
  ...overrides,
});

const diagnostics = (overrides: Partial<SshDiagnosticsSnapshot> = {}): SshDiagnosticsSnapshot => ({
  sshAvailable: true,
  attempted: 2,
  eligible: 2,
  limit: 16,
  diagnostics: [
    { alias: "github-personal", hostName: "github.com", status: { health: "ok", label: "Connection verified", detail: "SSH authentication succeeded." } },
    { alias: "gitlab-work", hostName: "gitlab.com", status: { health: "error", label: "Host key unknown", detail: "The host key is not trusted yet." } },
  ],
  ...overrides,
});

const invoked: string[] = [];
const count = (command: string) => invoked.filter((c) => c === command).length;

function backend(handlers: Record<string, () => unknown>): Backend {
  return {
    native: false,
    async invoke<T>(command: string) {
      invoked.push(command);
      const handler = handlers[command];
      if (!handler) throw { code: "unsupported", message: `No handler for ${command}`, hint: null, detail: null };
      return structuredClone(handler()) as T;
    },
    listen: async () => () => {},
  };
}

beforeEach(() => {
  resetQueryCache();
  invoked.length = 0;
});

describe("Git & SSH page", () => {
  it("renders summary, profiles, aliases, keys, includes and authentication", async () => {
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics() }));
    render(<GitSsh />);

    expect(await screen.findByRole("heading", { level: 1, name: "Git & SSH" })).toBeInTheDocument();
    expect(screen.getByText("Global Dev")).toBeInTheDocument();
    expect(screen.getByText(/1 invalid profile entr/)).toBeInTheDocument();
    expect(screen.getByText(`gitdir:${HOME}/Projects/work/**`)).toBeInTheDocument();

    expect(screen.getByRole("button", { name: /Personal/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Broken/ })).toBeInTheDocument();
    expect((await screen.findAllByText("github-personal")).length).toBeGreaterThan(0);
    expect(screen.getByText("Wildcard pattern")).toBeInTheDocument();
    expect(screen.getByText("id_ed25519_personal.pub")).toBeInTheDocument();
    expect(screen.getByText(/SHA256:edtest123/)).toBeInTheDocument();
    expect(screen.getByText("id_rsa_old.pub")).toBeInTheDocument();
    expect(screen.getAllByText("Private key missing").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Signed in, inactive").length).toBeGreaterThan(0);
    // Parser-derived values are labelled as such, with limitations disclosed.
    expect(screen.getAllByText("Parsed").length).toBeGreaterThan(0);
    expect(screen.queryByText(/resolved by OpenSSH/)).not.toBeInTheDocument();
    expect(screen.getByText(/Uses ProxyCommand/)).toBeInTheDocument();
    expect(screen.getByText("User global-user (~/.ssh/config)")).toBeInTheDocument();
    expect(screen.getByText(/and 3 more not shown/)).toBeInTheDocument();
    expect(screen.getByText("How these values were read")).toBeInTheDocument();
    // Diagnostics have not run.
    expect(screen.getByText("Not run yet.")).toBeInTheDocument();
    expect(screen.queryByText("Connection verified")).not.toBeInTheDocument();
  });

  it("never runs SSH diagnostics on mount or refresh", async () => {
    const user = userEvent.setup();
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics() }));
    render(<GitSsh />);
    await screen.findByRole("button", { name: /Personal/ });
    expect(count("git_snapshot")).toBe(1);
    expect(count("ssh_diagnostics")).toBe(0);
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(count("git_snapshot")).toBe(2));
    expect(count("ssh_diagnostics")).toBe(0);
    expect(screen.getByText(/may execute commands|can execute commands/)).toBeInTheDocument();
  });

  it("runs SSH diagnostics only on explicit request, with a loading state", async () => {
    const user = userEvent.setup();
    let release: (v: SshDiagnosticsSnapshot) => void = () => {};
    const pending = new Promise<SshDiagnosticsSnapshot>((r) => (release = r));
    setBackend({
      native: false,
      async invoke<T>(command: string) {
        invoked.push(command);
        if (command === "git_snapshot") return structuredClone(snapshot()) as T;
        if (command === "ssh_diagnostics") return (await pending) as T;
        throw { code: "unsupported", message: command, hint: null, detail: null };
      },
      listen: async () => () => {},
    });
    render(<GitSsh />);
    await user.click(await screen.findByRole("button", { name: "Run checks" }));
    expect(count("ssh_diagnostics")).toBe(1);
    expect(screen.getByRole("button", { name: /Running checks/ })).toBeDisabled();
    release(diagnostics());
    expect(await screen.findByText("Connection verified")).toBeInTheDocument();
    expect(screen.getByText("Host key unknown")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Run checks again" })).toBeEnabled();
    expect(count("ssh_diagnostics")).toBe(1);
  });

  it("reports when only some aliases were checked", async () => {
    const user = userEvent.setup();
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics({ eligible: 20, attempted: 2, limit: 16 }) }));
    render(<GitSsh />);
    await user.click(await screen.findByRole("button", { name: "Run checks" }));
    expect(await screen.findByText("Checked 2 of 20 aliases")).toBeInTheDocument();
  });

  it("shows profile details for the selected profile, including validation errors", async () => {
    const user = userEvent.setup();
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics() }));
    render(<GitSsh />);
    await screen.findByRole("button", { name: /Broken/ });
    await user.click(screen.getByRole("button", { name: /Broken/ }));
    expect(await screen.findByText("Commit email must look like name@example.com.")).toBeInTheDocument();
    expect(screen.getByText("Profile validation errors")).toBeInTheDocument();
    expect(screen.getByText("Config file exists")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /Work/ }));
    expect(await screen.findByText(`${HOME}/Projects/work`)).toBeInTheDocument();
    expect(screen.getByText("dev@company.example")).toBeInTheDocument();
  });

  it("filters profiles by search text", async () => {
    const user = userEvent.setup();
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics() }));
    render(<GitSsh />);
    await screen.findByRole("button", { name: /Broken/ });
    await user.type(screen.getByRole("textbox", { name: "Filter profiles" }), "personal");
    expect(screen.getByRole("button", { name: /Personal/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Broken/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Work/ })).not.toBeInTheDocument();
  });

  it("shows a loading state while snapshots are pending", () => {
    setBackend({
      native: false,
      invoke: () => new Promise(() => {}),
      listen: async () => () => {},
    });
    render(<GitSsh />);
    expect(screen.getByRole("heading", { level: 1, name: "Git & SSH" })).toBeInTheDocument();
    expect(screen.getByLabelText("Loading")).toBeInTheDocument();
  });

  it("shows an error state when the Git snapshot fails", async () => {
    setBackend(
      backend({
        git_snapshot: () => {
          throw { code: "io", message: "Git configuration could not be read.", hint: "Retry.", detail: null };
        },
        ssh_diagnostics: () => diagnostics(),
      }),
    );
    render(<GitSsh />);
    expect(await screen.findByText("Git configuration could not be read.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("shows empty states when nothing is discovered", async () => {
    setBackend(
      backend({
        git_snapshot: () =>
          snapshot({
            profiles: [],
            invalidProfileEntries: 0,
            globalIncludes: [],
            sshConfig: {
              present: false,
              readable: false,
              health: "missing",
              label: "No SSH configuration found",
              detail: "No ~/.ssh/config file exists on this machine.",
              aliases: [],
              warnings: [],
              omittedWarnings: 0,
              globalOptions: [],
              limitations: [],
            },
            sshKeys: [],
          }),
        ssh_diagnostics: () => diagnostics({ attempted: 0, diagnostics: [] }),
      }),
    );
    render(<GitSsh />);
    expect(await screen.findByText("No Git profiles found")).toBeInTheDocument();
    expect(screen.getByText("No SSH configuration found")).toBeInTheDocument();
    expect(screen.getByText("No public keys found")).toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole("button", { name: "Run checks" }));
    expect(await screen.findByText(/No concrete SSH aliases to check/)).toBeInTheDocument();
  });

  it("keeps profiles visible when only SSH diagnostics fail", async () => {
    setBackend(
      backend({
        git_snapshot: () => snapshot(),
        ssh_diagnostics: () => {
          throw { code: "io", message: "SSH diagnostics unavailable.", hint: null, detail: null };
        },
      }),
    );
    render(<GitSsh />);
    expect(await screen.findByRole("button", { name: /Personal/ })).toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole("button", { name: "Run checks" }));
    expect(await screen.findByText("SSH diagnostics unavailable.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Personal/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("renders deterministic browser mock data", async () => {
    setBackend(createMockBackend({ latency: 0 }));
    render(<GitSsh />);
    expect((await screen.findAllByText("Personal")).length).toBeGreaterThan(0);
    expect((await screen.findAllByText("github-personal")).length).toBeGreaterThan(0);
    expect(screen.queryByText("Connection verified")).not.toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole("button", { name: "Run checks" }));
    expect(await screen.findByText("Connection verified")).toBeInTheDocument();
  });

  it("labels the profile list as a group", async () => {
    setBackend(backend({ git_snapshot: () => snapshot(), ssh_diagnostics: () => diagnostics() }));
    render(<GitSsh />);
    expect(await screen.findByRole("group", { name: "Git profiles" })).toBeInTheDocument();
  });

  it("changes nothing until the user confirms writing the config", async () => {
    const calls: string[] = [];
    const base = backend({ git_snapshot: () => snapshot() });
    setBackend({ ...base, invoke: <T,>(command: string, args?: Record<string, unknown>) => {
      calls.push(command);
      return command === "git_apply_config" ? Promise.resolve("/backup" as T) : base.invoke<T>(command, args);
    } });
    const user = userEvent.setup();
    render(<GitSsh />);
    await screen.findByRole("button", { name: /Personal/ });
    await user.click(screen.getByRole("button", { name: "Write Git & SSH config" }));
    expect(calls).not.toContain("git_apply_config");
    await user.click(screen.getByRole("button", { name: "Write config" }));
    await waitFor(() => expect(calls).toContain("git_apply_config"));
  });

  it("requires every field before saving a profile", async () => {
    setBackend(backend({ git_snapshot: () => snapshot() }));
    const user = userEvent.setup();
    render(<GitSsh />);
    await screen.findByRole("button", { name: /Personal/ });
    await user.click(screen.getByRole("button", { name: "Add profile" }));
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Fill in every field.");
  });
});
