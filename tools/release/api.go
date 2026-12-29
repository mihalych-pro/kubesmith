package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"time"
)

type client struct {
	base, uploads, header, token string
}

func githubClient() *client {
	return &client{"https://api.github.com/repos/" + githubProject, "https://uploads.github.com/repos/" + githubProject, "Authorization", "Bearer " + os.Getenv("GH_TOKEN")}
}

func gitlabClient() *client {
	return &client{os.Getenv("CI_API_V4_URL") + "/projects/" + os.Getenv("CI_PROJECT_ID"), "", "JOB-TOKEN", os.Getenv("CI_JOB_TOKEN")}
}

var missing = errors.New("resource does not exist")

func (c *client) request(method, url, content string, body io.Reader) (io.ReadCloser, error) {
	if c.token == "" || c.token == "Bearer " {
		return nil, errors.New("missing release credentials")
	}
	req, err := http.NewRequest(method, url, body)
	if err != nil {
		return nil, err
	}
	req.Header.Set(c.header, c.token)
	if content != "" {
		req.Header.Set("Content-Type", content)
	}
	if f, ok := body.(*os.File); ok {
		info, err := f.Stat()
		if err != nil {
			return nil, err
		}
		req.ContentLength = info.Size()
	}
	transport := http.Client{Timeout: 10 * time.Minute, CheckRedirect: func(next *http.Request, via []*http.Request) error {
		if len(via) > 4 || method != "GET" || next.URL.Scheme != "https" {
			return errors.New("unexpected release redirect")
		}
		if next.URL.Host != req.URL.Host {
			next.Header.Del(c.header)
		}
		return nil
	}}
	res, err := transport.Do(req)
	if err != nil {
		return nil, fmt.Errorf("%s %s failed", method, req.URL.Path)
	}
	if res.StatusCode == 404 {
		res.Body.Close()
		return nil, missing
	}
	if res.StatusCode < 200 || res.StatusCode >= 300 {
		res.Body.Close()
		return nil, fmt.Errorf("%s %s: %s", method, req.URL.Path, res.Status)
	}
	return res.Body, nil
}

func (c *client) json(method, path string, input, out any) error {
	var body io.Reader
	if input != nil {
		data, err := json.Marshal(input)
		if err != nil {
			return err
		}
		body = bytes.NewReader(data)
	}
	reader, err := c.request(method, c.base+path, "application/json", body)
	if err != nil {
		return err
	}
	defer reader.Close()
	return json.NewDecoder(reader).Decode(out)
}

func (c *client) upload(method, url, path string) error {
	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	res, err := c.request(method, url, "application/octet-stream", f)
	if err != nil {
		return err
	}
	return res.Close()
}

type asset struct {
	Name   string `json:"name"`
	URL    string `json:"url,omitempty"`
	Digest string `json:"digest,omitempty"`
}

type entry struct {
	ID                      int64
	Tag                     string `json:"tag_name"`
	Name, Body, Description string
	Draft, Prerelease       bool
	Commit                  struct{ ID string }
}

func (s service) checkTag(r release) error {
	if s.gitlab {
		var tag struct{ Commit struct{ ID string } }
		if err := s.api.json("GET", "/repository/tags/"+r.tag(), nil, &tag); err != nil {
			return err
		}
		if tag.Commit.ID == r.revision {
			return nil
		}
	} else {
		var commit struct{ SHA string }
		if err := s.api.json("GET", "/commits/refs/tags/"+r.tag(), nil, &commit); err != nil {
			return err
		}
		if commit.SHA == r.revision {
			return nil
		}
	}
	return errors.New("release tag points to another revision")
}

func (s service) entries() (map[string]entry, error) {
	all := map[string]entry{}
	for page := 1; ; page++ {
		var items []entry
		if err := s.api.json("GET", fmt.Sprintf("/releases?per_page=100&page=%d", page), nil, &items); err != nil {
			return nil, err
		}
		if items == nil {
			return nil, errors.New("missing release page")
		}
		for _, item := range items {
			if s.gitlab {
				item.Body = item.Description
			}
			if _, exists := all[item.Tag]; exists {
				return nil, fmt.Errorf("duplicate release tag %s", item.Tag)
			}
			all[item.Tag] = item
		}
		if len(items) < 100 {
			return all, nil
		}
	}
}
