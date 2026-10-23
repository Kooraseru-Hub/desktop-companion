-- ci/validation/registry.luau
--!strict

local Registry = {}

--# Modules

local Test = require("../libraries/testing/test")
local Policy = require("./policy")
local Repository = require("./repository")
local ReleaseValidation = require("../publication/releases/validate")
local ConfigTests = require("./tests/config")
local CatalogueTests = require("./tests/catalogue")
local ArtifactTests = require("./tests/artifacts")
local RuleTests = require("./tests/rules")
local GateTests = require("./tests/gate")
local WorkflowValidation = require("./workflows")
local AccessTests = require("../security/access/tests/policy")
local PublicationTests = require("../security/access/tests/publication")
local ControlTests = require("../integration/tests/config")
local SourceApprovalTests = require("../integration/tests/source-approval")
local SourcePromotionTests = require("../integration/tests/source-promotion")
local PolicyTests = require("./tests/policy")
local ModuleTests = require("../integration/tests/modules")
local RequestTests = require("../integration/tests/request")
local CanonicalTests = require("./tests/canonical")
local ReceiptAuthenticationTests = require("../security/receipts/tests/authentication")
local TestingTests = require("./tests/testing")
local PluginTests = require("./tests/plugins")
local ActivationTests = require("./tests/activation")
local WorkflowTests = require("./tests/workflows")
local EntrypointTests = require("./tests/entrypoints")
local CoverageTests = require("../fabricator/tests/coverage")
local WorkshopTests = require("./tests/workshop")
local TargetTests = require("../fabricator/tests/targets")
local DiscoveryTests = require("../fabricator/tests/discovery")
local ProviderTests = require("./tests/providers")
local ReceiptBundleTests = require("../security/receipts/tests/bundles")
local VersionTests = require("../publication/releases/tests/versions")
local ReleaseBehaviorTests = require("../publication/releases/tests/behavior")
local ReleasePublicationTests = require("../publication/releases/tests/publication")
local NativeCheckoutTests = require("../fabricator/tests/checkout")
local DocumentTests = require("./tests/documents")
local ProjectTests = require("../fabricator/tests/project")
local PreflightTests = require("./tests/preflight")
local GitHubConfigurationTests = require("../integration/github/tests/definitions")

--# Types

export type Check = {
	id: string,
	kind: string,
	path: string,
	Run: (string?) -> (),
	cases: { string }?,
	children: { Check }?,
}
export type Group = { name: string, checks: { Check } }

--# Functions

-- Registration is shared; only the full runner owns accepted evidence and release plans.
function Registry.Groups(onReport: ((Test.Report) -> ())?, localOnly: boolean?): { Group }
	local metadata: { [unknown]: { string } } = {}
	local function suiteCheck<Input, Output>(suite: Test.Suite<Input, Output>): (string?) -> ()
		local function execute(selected: string?)
			suite:Run(onReport, selected)
		end
		local names = {}
		for _, case in suite.Cases do
			table.insert(names, case.Name)
		end
		metadata[execute] = names
		return execute
	end
	local groups: { Group } = {
		{
			name = "Configuration",
			checks = {
				{
					id = "validation.preflight.tests",
					kind = "test",
					path = "ci/validation/tests/preflight.luau",
					Run = suiteCheck(PreflightTests),
				},
				{
					id = "validation.documents.tests",
					kind = "test",
					path = "ci/validation/tests/documents.luau",
					Run = suiteCheck(DocumentTests),
				},
				{
					id = "validation.github-configuration.tests",
					kind = "test",
					path = "ci/integration/github/tests/definitions.luau",
					Run = suiteCheck(GitHubConfigurationTests),
				},
				{
					id = "validation.project.tests",
					kind = "test",
					path = "ci/fabricator/tests/project.luau",
					Run = suiteCheck(ProjectTests),
				},
				{
					id = "validation.coverage.tests",
					kind = "test",
					path = "ci/fabricator/tests/coverage.luau",
					Run = suiteCheck(CoverageTests),
				},
				{
					id = "validation.activation.tests",
					kind = "test",
					path = "ci/validation/tests/activation.luau",
					Run = suiteCheck(ActivationTests),
				},
				{
					id = "luau.testing",
					kind = "test",
					path = "ci/validation/tests/testing.luau",
					Run = suiteCheck(TestingTests),
				},
				{
					id = "validation.plugins.tests",
					kind = "test",
					path = "ci/validation/tests/plugins.luau",
					Run = suiteCheck(PluginTests),
				},
				{
					id = "validation.workshop.tests",
					kind = "test",
					path = "ci/validation/tests/workshop.luau",
					Run = suiteCheck(WorkshopTests),
				},
				{
					id = "validation.targets.tests",
					kind = "test",
					path = "ci/fabricator/tests/targets.luau",
					Run = suiteCheck(TargetTests),
				},
				{
					id = "validation.discovery.tests",
					kind = "test",
					path = "ci/fabricator/tests/discovery.luau",
					Run = suiteCheck(DiscoveryTests),
				},
				{
					id = "validation.providers.tests",
					kind = "test",
					path = "ci/validation/tests/providers.luau",
					Run = suiteCheck(ProviderTests),
				},
				{
					id = "validation.policy",
					kind = "static",
					path = "ci/validation/policy.luau",
					Run = Policy.Run,
				},
				{
					id = "validation.policy.tests",
					kind = "test",
					path = "ci/validation/tests/policy.luau",
					Run = PolicyTests.Run,
				},
				{
					id = "validation.canonical.tests",
					kind = "test",
					path = "ci/validation/tests/canonical.luau",
					Run = CanonicalTests.Run,
				},
				{
					id = "validation.repository",
					kind = "static",
					path = "ci/validation/repository.luau",
					Run = Repository.Run,
				},
				{
					id = "validation.releases",
					kind = "static",
					path = "ci/publication/releases/validate.luau",
					Run = if localOnly
						then function()
							ReleaseValidation.Check("")
						end
						else ReleaseValidation.Run,
				},
				{
					id = "validation.config.tests",
					kind = "test",
					path = "ci/validation/tests/config.luau",
					Run = suiteCheck(ConfigTests),
				},
				{
					id = "validation.catalogue.tests",
					kind = "test",
					path = "ci/validation/tests/catalogue.luau",
					Run = suiteCheck(CatalogueTests),
				},
				{
					id = "validation.artifacts.tests",
					kind = "test",
					path = "ci/validation/tests/artifacts.luau",
					Run = ArtifactTests.Run,
				},
				{
					id = "validation.rules.tests",
					kind = "test",
					path = "ci/validation/tests/rules.luau",
					Run = suiteCheck(RuleTests),
				},
				{
					id = "validation.gate.tests",
					kind = "test",
					path = "ci/validation/tests/gate.luau",
					Run = suiteCheck(GateTests),
				},
			},
		},
		{
			name = "Workflow rules",
			checks = {
				{
					id = "validation.workflows",
					kind = "static",
					path = "ci/validation/workflows.luau",
					Run = WorkflowValidation.Run,
				},
				{
					id = "validation.entrypoints.tests",
					kind = "test",
					path = "ci/validation/tests/entrypoints.luau",
					Run = suiteCheck(EntrypointTests),
				},
				{
					id = "validation.workflows.tests",
					kind = "test",
					path = "ci/validation/tests/workflows.luau",
					Run = suiteCheck(WorkflowTests),
				},
			},
		},
		{
			name = "Access policy",
			checks = {
				{
					id = "validation.access.tests",
					kind = "test",
					path = "ci/security/access/tests/policy.luau",
					Run = AccessTests.Run,
				},
				{
					id = "validation.publication.tests",
					kind = "test",
					path = "ci/security/access/tests/publication.luau",
					Run = PublicationTests.Run,
				},
				{
					id = "validation.controls.tests",
					kind = "test",
					path = "ci/integration/tests/config.luau",
					Run = ControlTests.Run,
				},
				{
					id = "validation.source-approval.tests",
					kind = "test",
					path = "ci/integration/tests/source-approval.luau",
					Run = SourceApprovalTests.Run,
				},
				{
					id = "validation.source-promotion.tests",
					kind = "test",
					path = "ci/integration/tests/source-promotion.luau",
					Run = suiteCheck(SourcePromotionTests),
				},
				{
					id = "validation.request.tests",
					kind = "test",
					path = "ci/integration/tests/request.luau",
					Run = RequestTests.Run,
				},
				{
					id = "validation.modules.tests",
					kind = "test",
					path = "ci/integration/tests/modules.luau",
					Run = ModuleTests.Run,
				},
			},
		},
		{
			name = "Receipts",
			checks = {
				{
					id = "validation.authentication.tests",
					kind = "test",
					path = "ci/security/receipts/tests/authentication.luau",
					Run = ReceiptAuthenticationTests.Run,
				},
				{
					id = "validation.receipts.tests",
					kind = "test",
					path = "ci/security/receipts/tests",
					Run = suiteCheck(ReceiptBundleTests),
				},
			},
		},
		{
			name = "Release tooling",
			checks = {
				{
					id = "validation.release-tooling.tests",
					kind = "test",
					path = "ci/publication/releases/tests",
					Run = function() end,
					children = {
						{
							id = "validation.versions.tests",
							kind = "test",
							path = "ci/publication/releases/tests/versions.luau",
							Run = suiteCheck(VersionTests),
						},
						{
							id = "validation.release-behavior.tests",
							kind = "test",
							path = "ci/publication/releases/tests/behavior.luau",
							Run = suiteCheck(ReleaseBehaviorTests),
						},
						{
							id = "validation.release-publication.tests",
							kind = "test",
							path = "ci/publication/releases/tests/publication.luau",
							Run = suiteCheck(ReleasePublicationTests),
						},
						{
							id = "validation.checkout.tests",
							kind = "test",
							path = "ci/fabricator/tests/checkout.luau",
							Run = suiteCheck(NativeCheckoutTests),
						},
					},
				},
			},
		},
	}
	local seen: { [string]: boolean } = {}
	local function prepare(check: Check)
		assert(not seen[check.id], "duplicate check ID: " .. check.id)
		seen[check.id] = true
		check.cases = metadata[check.Run]
		if check.children then
			local children = check.children
			for _, child in children do
				prepare(child)
			end
			check.Run = function(selected: string?)
				assert(selected == nil, "select a child check before selecting a case")
				for _, child in children do
					child.Run()
				end
			end
		end
	end
	for _, group in groups do
		for _, check in group.checks do
			prepare(check)
		end
	end
	return groups
end

return Registry
