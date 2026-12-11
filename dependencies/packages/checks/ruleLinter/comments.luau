-- dependencies/packages/checks/ruleLinter/comments.luau
--!strict

const Parser = require("@std/syntax/parser")
const Syntax = require("@std/syntax")
const Visitor = require("@std/syntax/visitor")

type CommentCallback = (string, Syntax.Span, boolean) -> ()

--- Visit each parsed comment once, preserving its source span and block-comment flag.
local function visitComments(file: Syntax.CstParseResult, callback: CommentCallback)
	local seen: { [string]: boolean } = {}

	local function visitTrivia(trivia: Syntax.Trivia)
		if trivia.tag ~= "comment" and trivia.tag ~= "blockcomment" then
			return
		end
		local span = trivia.location
		local key = `{span.beginLine}:{span.beginColumn}`
		if not seen[key] then
			seen[key] = true
			callback(trivia.text, span, trivia.tag == "blockcomment")
		end
	end

	local function visitToken(token: Syntax.CstToken): boolean
		for _, trivia in token.leadingTrivia do
			visitTrivia(trivia)
		end
		for _, trivia in token.trailingTrivia do
			visitTrivia(trivia)
		end
		return true
	end

	local visitor = Visitor.create()
	visitor.visitToken = visitToken
	Visitor.visitBlock(file.root, visitor)
	visitToken(file.eof)
end

--- Parse source and forward only line comments; malformed source is left to the parser diagnostics.
local function visitLineComments(source: string, callback: (string, Syntax.Span) -> ())
	local parsed, file = pcall(Parser.parse, source)
	if parsed then
		visitComments(file, function(text, span, block)
			if not block then
				callback(text, span)
			end
		end)
	end
end

return { VisitComments = visitComments, VisitLineComments = visitLineComments }
