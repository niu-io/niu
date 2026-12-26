# Licensing

**Niu** is copyright © 2026 **Niu** and is offered under a **dual-licensing model**:

1. **GNU Affero General Public License v3.0 (AGPL-3.0-only)** — Open Source License
2. **Niu Commercial License** — Commercial & Enterprise License

---

## 1. Open Source License — GNU AGPL-3.0-only

The full license text is provided verbatim in [`LICENSE`](LICENSE).

You may use Niu for personal, academic or commercial purposes under the AGPL. When distributing covered software, follow the license terms for notices, source and redistribution. If you modify Niu and your version supports remote network interaction, Section 13 requires you to prominently offer everyone who interacts with it remotely access to the Corresponding Source of that version at no charge.

## 2. Niu Commercial License

If you need different terms for a proprietary distribution, embedded product or hosted deployment, contact [hi@niu.io](mailto:hi@niu.io). Commercial rights are granted under a separate agreement. You can also ask about support, service levels and custom Provider integrations.

## 3. Prior releases, third-party components, and contributions

- **Prior releases**: Historical commits, release tags, container images, and published packages issued before this dual-licensing transition remain available under the **MIT License** for those specific historical snapshots. All subsequent development and releases are governed by this dual-licensing model (`AGPL-3.0-only` / Niu Commercial License).
- **Third-party components**: Selectively reused third-party modules — including the LiteLLM Rust modules, the LiteLLM cost engine, shadcn/ui dashboard components, and icon sets — retain their original copyright and licenses. See [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) and [`NOTICE`](NOTICE). Nothing in this document relicenses third-party material.
- **Contributions**: By submitting a pull request or contribution to this repository, you grant Niu permission to distribute your contribution under both GNU AGPL-3.0-only and the Niu Commercial License.

## 4. Composed distributions

The hosted `niu.io` service and self-hosted Enterprise distributions combine this repository with closed-source plugins. Those composed distributions are licensed under the **Niu Commercial License**; the AGPL-3.0-only grant in this repository covers the public core and its built-in open-source plugins as published here. See [enterprise-composition.md](docs/architecture/enterprise-composition.md) for the plugin boundary.
