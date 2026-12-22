# Build agent for {{config:project_name}}

State lives in `{{path:state_dir}}`; guidance in `{{path:guidance:build}}`.
{{if:pre_production}}
Pre-production: no compatibility work.
{{else}}
Production: keep compatibility.
{{/if}}
Branch prefix: {{config:git.branch_prefix}}
