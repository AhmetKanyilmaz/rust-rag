import { useMemo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import rehypeSanitize from "rehype-sanitize";
import remarkGfm from "remark-gfm";

import { remarkCitations } from "../lib/remarkCitations";

type Props = {
  children: string;
  onCitationClick: (sourceId: string) => void;
};

export function MarkdownAnswer({ children, onCitationClick }: Props) {
  const components = useMemo<Components>(
    () => ({
      a({ href, children: linkChildren, ...props }) {
        if (!href?.startsWith("#source:")) {
          return <span>{linkChildren}</span>;
        }
        return (
          <a
            {...props}
            href={href}
            className="citation-link"
            onClick={(event) => {
              event.preventDefault();
              onCitationClick(href.slice("#source:".length));
            }}
          >
            {linkChildren}
          </a>
        );
      },
      pre({ children: code }) {
        return <pre className="code-block">{code}</pre>;
      },
      code({ className, children: code, ...props }) {
        const inline = !className;
        return (
          <code className={inline ? "inline-code" : className} {...props}>
            {code}
          </code>
        );
      },
    }),
    [onCitationClick],
  );

  return (
    <div className="markdown-body">
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkCitations]}
        rehypePlugins={[rehypeSanitize]}
        components={components}
      >
        {children}
      </ReactMarkdown>
    </div>
  );
}
