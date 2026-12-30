pub(super) fn of(path: &str) -> Option<&'static str> {
    Some(match path {
        "cargo" => "-C= -Z= --color= --config= --manifest-path=",
        "cargo run" => {
            "-F= -Z= -j= -p= --bin= --color= --config= --example= --features= --jobs= \
             --manifest-path= --package= --profile= --target= --target-dir="
        }
        "curl" => {
            "-A= -C= -D= -E= -F= -H= -K= -P= -Q= -T= -U= -X= -Y= -b= -c= -d= -e= -h~ -m= -o= -r= \
             -t= -u= -w= -x= -y= -z="
        }
        "docker" => "-H= -c= -l= --config= --context= --host= --log-level=",
        "docker build" => "-c= -f= -m= -o= -t=",
        "docker compose" | "docker-compose" => {
            "-f= -p= --ansi= --env-file= --file= --parallel= --profile= --progress= \
             --project-directory= --project-name="
        }
        "docker compose down" | "docker-compose down" => "-t=",
        "docker compose exec" | "docker-compose exec" => {
            "-e= -u= -w= --env= --index= --user= --workdir="
        }
        "docker compose logs" | "docker-compose logs" => "-n=",
        "docker compose run" | "docker-compose run" => {
            "-e= -l= -p= -u= -v= -w= --entrypoint= --env= --label= --name= --publish= --user= \
             --volume= --workdir="
        }
        "docker compose up" | "docker-compose up" => "-t=",
        "docker exec" | "docker container exec" => {
            "-e= -u= -w= --detach-keys= --env= --env-file= --user= --workdir="
        }
        "docker images" => "-f=",
        "docker logs" => "-n=",
        "docker ps" => "-f= -n=",
        "docker rm" | "docker system prune" => "",
        "docker run" | "docker container run" => {
            "-a= -c= -e= -h= -l= -m= -p= -u= -v= -w= --add-host= --cap-add= --cap-drop= --cpus= \
             --device= --entrypoint= --env= --env-file= --gpus= --hostname= --ip= --label= \
             --memory= --mount= --name= --network= --pid= --platform= --publish= --pull= \
             --restart= --security-opt= --shm-size= --tmpfs= --ulimit= --user= --volume= \
             --workdir="
        }
        "gh" => "-R= --repo=",
        "git" => "-C= -c= --git-dir= --namespace= --work-tree=",
        "git add" | "git reset" => "-U=",
        "git branch" => "-u=",
        "git checkout" => "-B= -U= -b=",
        "git cherry-pick" => "-S~ -X= -m=",
        "git clean" => "-e=",
        "git clone" => "-b= -c= -j= -o= -u=",
        "git commit" => "-C= -F= -S~ -U= -c= -m= -t= -u~",
        "git fetch" => "-j= -o=",
        "git grep" => "-A= -B= -C= -O~ -e= -f= -m=",
        "git log" => "-G= -L= -S= -U= -l= -n=",
        "git merge" => "-F= -S~ -X= -m= -s=",
        "git pull" => "-S~ -X= -j~ -o= -r~ -s=",
        "git push" => "-o=",
        "git rebase" => "-C= -S~ -X= -r~ -s= -x=",
        "git rm" => "",
        "git stash push" => "-U= -m=",
        "git status" => "-M~ -u~",
        "git switch" => "-C= -c=",
        "git tag" => "-F= -m= -n~ -u=",
        "helm" => "-n= --kube-context= --kubeconfig= --namespace=",
        "jq" => "-L= -f~",
        "kubectl" => {
            "-n= -s= --as= --cluster= --context= --kubeconfig= --namespace= --server= --user="
        }
        "kubectl exec" => "-c= -f= -n=",
        "kubectl get" => "-L= -f= -k= -l= -n= -o=",
        "kubectl logs" => "-c= -l= -n=",
        "npm" => "-C= -w= --loglevel= --prefix= --registry= --workspace=",
        "make" => "-C= -E= -I= -O~ -W= -f= -j~ -l~ -o=",
        "node" => "-C= -r= --conditions= --env-file= --import= --require=",
        "pytest" => "-W= -c= -k= -m= -n= -o= -p= -r=",
        "python3" | "python" => "-W= -X=",
        "rg" => "-A= -B= -C= -E= -M= -T= -d= -e= -f= -g= -j= -m= -r= -t=",
        "rsync" => "-@= -B= -M= -T= -e= -f=",
        "wget" => "-A= -B= -D= -I= -O= -P= -Q= -R= -T= -U= -X= -a= -e= -i= -l= -o= -t= -w=",
        _ => return None,
    })
}
