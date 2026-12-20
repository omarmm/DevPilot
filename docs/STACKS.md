# Stacks

The Stacks page shows what your projects need, found from their files, and installs it only after you confirm the exact command.

## Detection (no AI, no network)
For every discovered project DevPilot reads `package.json`, `composer.json`, `requirements*.txt`, `pyproject.toml`, `.env*` and compose files (each at most 1 MiB). It reports why a component matched (for example "package.json uses mongoose"). It never shows or stores values from `.env` files.

## Installing
- `apt` components run `pkexec apt-get install -y <packages>`.
- `docker` components run an isolated container named `devpilot-<id>`, bound to `127.0.0.1`, with a named data volume. If the default port is taken the next free port is used and shown first. Removing the container keeps the volume.
- `manual` components only open an https link.

## Your own components
Create `~/.config/devpilot/stacks.json`. Entries with a built-in id replace it; new ids are added. Invalid entries are skipped and listed on the page.

```json
{
  "components": [
    {
      "id": "rabbitmq",
      "name": "RabbitMQ",
      "description": "Message broker.",
      "detect": { "npm": ["amqplib"], "python": ["pika"], "text": ["amqp://"] },
      "installed_if": { "commands": ["rabbitmq-server"], "packages": ["rabbitmq-server"] },
      "install": { "type": "apt", "packages": ["rabbitmq-server"] }
    },
    {
      "id": "mongodb",
      "name": "MongoDB 6",
      "installed_if": { "container": true },
      "install": { "type": "docker", "image": "mongo:6", "port": 27017, "volume": "/data/db" }
    }
  ]
}
```

Package names, image names, ports, volumes and environment variables are validated; shell text is never accepted.

## Hiding defaults
"Default tools" hides package groups and database servers you do not use. Hidden tools disappear from Environment, Databases and the overview counts. Nothing is uninstalled.
